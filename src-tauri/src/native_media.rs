use crate::{
    domain::MediaDetails,
    error::{AppError, Result},
    process,
};
use serde_json::{json, Value};
use std::{
    io::{ErrorKind, SeekFrom},
    path::Path,
    time::{Duration, Instant},
};
use tokio::{
    fs::{File, OpenOptions},
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt, BufReader},
    sync::watch,
};

mod flac_encode;

// The parsers only claim containers whose tracks and metadata they can describe.
// An unsupported layout is passed to the existing path, not treated as corrupt.
type Inspection = (Vec<Value>, MediaDetails);
const TAG_LIMIT: u64 = 256 * 1024;
const CHUNK_LIMIT: usize = 128;
const OGG_LIMIT: u64 = 32 * 1024 * 1024;

#[derive(Clone, Copy)]
struct Wave {
    channels: u16,
    sample_rate: u32,
    bits: u16,
    alignment: u16,
    start: u64,
    bytes: u32,
    plain: bool,
}

struct WaveTags {
    artist: Option<String>,
    comments: Option<Vec<(&'static str, String)>>,
}

impl Wave {
    fn byte_rate(self) -> u32 {
        self.sample_rate * u32::from(self.alignment)
    }

    fn duration(self) -> f64 {
        f64::from(self.bytes) / f64::from(self.byte_rate())
    }
}

fn le16(bytes: [u8; 2]) -> u16 {
    u16::from_le_bytes(bytes)
}

fn le32(bytes: [u8; 4]) -> u32 {
    u32::from_le_bytes(bytes)
}

async fn wave(file: &mut File, length: u64, header: [u8; 12]) -> Option<(Wave, WaveTags)> {
    if &header[..4] != b"RIFF"
        || &header[8..] != b"WAVE"
        || u64::from(le32(header[4..8].try_into().ok()?)) + 8 != length
    {
        return None;
    }
    let mut cursor = 12;
    let mut format = None;
    let mut data = None;
    let mut list = None;
    for _ in 0..CHUNK_LIMIT {
        if cursor == length {
            let (channels, sample_rate, bits, alignment) = format?;
            let (start, bytes) = data?;
            if bytes == 0 || bytes % u32::from(alignment) != 0 {
                return None;
            }
            let plain = list.is_none() && start == 44;
            return Some((
                Wave {
                    channels,
                    sample_rate,
                    bits,
                    alignment,
                    start,
                    bytes,
                    plain,
                },
                list.unwrap_or(WaveTags {
                    artist: None,
                    comments: Some(Vec::new()),
                }),
            ));
        }
        if cursor + 8 > length {
            return None;
        }
        file.seek(SeekFrom::Start(cursor)).await.ok()?;
        let mut chunk = [0; 8];
        file.read_exact(&mut chunk).await.ok()?;
        let size = le32(chunk[4..].try_into().ok()?);
        let payload = cursor + 8;
        cursor = payload + u64::from(size) + u64::from(size % 2);
        if cursor > length {
            return None;
        }
        match &chunk[..4] {
            b"fmt " if format.is_none() && [16, 40].contains(&size) => {
                let mut fmt = [0; 40];
                file.read_exact(&mut fmt[..size as usize]).await.ok()?;
                let encoding = le16(fmt[..2].try_into().ok()?);
                let channels = le16(fmt[2..4].try_into().ok()?);
                let rate = le32(fmt[4..8].try_into().ok()?);
                let byte_rate = le32(fmt[8..12].try_into().ok()?);
                let alignment = le16(fmt[12..14].try_into().ok()?);
                let bits = le16(fmt[14..16].try_into().ok()?);
                let pcm = match (encoding, size) {
                    (1, 16) => true,
                    (0xfffe, 40) => {
                        // KSDATAFORMAT_SUBTYPE_PCM, serialized as a little-endian GUID.
                        let pcm_subtype = b"\x01\0\0\0\0\0\x10\0\x80\0\0\xaa\0\x38\x9b\x71";
                        let mask = le32(fmt[20..24].try_into().ok()?);
                        le16(fmt[16..18].try_into().ok()?) == 22
                            && le16(fmt[18..20].try_into().ok()?) == bits
                            && (mask == 0
                                || (channels, mask) == (1, 4)
                                || (channels, mask) == (2, 3))
                            && &fmt[24..] == pcm_subtype
                    }
                    _ => false,
                };
                if !pcm
                    || !(1..=2).contains(&channels)
                    || !(1..=384_000).contains(&rate)
                    || ![8, 16, 24, 32].contains(&bits)
                    || alignment != channels * (bits / 8)
                    || byte_rate != rate * u32::from(alignment)
                {
                    return None;
                }
                format = Some((channels, rate, bits, alignment));
            }
            b"data" if format.is_some() && data.is_none() => data = Some((payload, size)),
            b"LIST" if list.is_none() && u64::from(size) <= TAG_LIMIT => {
                let mut tags = vec![0; size as usize];
                file.read_exact(&mut tags).await.ok()?;
                list = Some(wave_tags(&tags)?);
            }
            _ => return None,
        }
    }
    None
}

fn wave_tags(tags: &[u8]) -> Option<WaveTags> {
    let mut tags = tags.strip_prefix(b"INFO")?;
    let mut artist = None;
    let mut comments = Some(Vec::<(&'static str, String)>::new());
    for _ in 0..CHUNK_LIMIT {
        if tags.is_empty() {
            return Some(WaveTags { artist, comments });
        }
        let (header, rest) = tags.split_at_checked(8)?;
        let size = le32(header[4..].try_into().ok()?);
        let padded = u64::from(size) + u64::from(size % 2);
        let (payload, rest) = rest.split_at_checked(usize::try_from(padded).ok()?)?;
        let key = match &header[..4] {
            b"IART" => "artist",
            b"INAM" => "title",
            b"ICMT" => "comment",
            b"ICOP" => "copyright",
            b"IGNR" => "genre",
            b"IPRD" => "album",
            b"ITRK" | b"IPRT" => "track",
            b"ICRD" => "date",
            b"ILNG" => "language",
            b"ISMP" => "timecode",
            b"ITCH" => "encoded_by",
            b"ISFT" => {
                tags = rest;
                continue;
            }
            _ => "",
        };
        let mut split = payload[..size as usize].splitn(2, |byte| *byte == 0);
        let text = std::str::from_utf8(split.next()?).ok();
        if key == "artist" && artist.is_none() {
            artist = Some(text?.chars().take(500).collect());
        }
        if let Some(fields) = &mut comments {
            if let Some(value) = text.filter(|_| {
                !key.is_empty()
                    && !fields.iter().any(|(existing, _)| *existing == key)
                    && split
                        .next()
                        .is_none_or(|tail| tail.iter().all(|byte| *byte == 0))
            }) {
                fields.push((key, value.to_owned()));
            } else {
                comments = None;
            }
        }
        tags = rest;
    }
    None
}

async fn flac(file: &mut File, length: u64) -> Option<MediaDetails> {
    file.seek(SeekFrom::Start(4)).await.ok()?;
    let mut cursor = 4;
    let mut duration = None;
    let mut artist = None;
    let mut comments = false;
    for index in 0..CHUNK_LIMIT {
        let mut block = [0; 4];
        file.read_exact(&mut block).await.ok()?;
        let size = u64::from(u32::from_be_bytes([0, block[1], block[2], block[3]]));
        cursor += 4 + size;
        if cursor + 2 > length {
            return None;
        }
        match block[0] & 0x7f {
            0 if index == 0 && size == 34 => {
                let mut body = [0; 34];
                file.read_exact(&mut body).await.ok()?;
                let packed = u64::from_be_bytes(body[10..18].try_into().ok()?);
                let rate = (packed >> 44) as u32;
                let samples = packed & ((1u64 << 36) - 1);
                if rate == 0 || samples == 0 {
                    return None;
                }
                duration = Some(samples as f64 / f64::from(rate));
            }
            1 | 3 if index > 0 => {
                file.seek(SeekFrom::Start(cursor)).await.ok()?;
            }
            4 if index > 0 && !comments && size <= TAG_LIMIT => {
                let mut body = vec![0; size as usize];
                file.read_exact(&mut body).await.ok()?;
                artist = vorbis_artist(&body, false)?;
                comments = true;
            }
            // Pictures and other blocks fall back to the existing analyzer.
            _ => return None,
        }
        if block[0] & 0x80 != 0 {
            let mut sync = [0; 2];
            file.read_exact(&mut sync).await.ok()?;
            if sync[0] != 0xff || ![0xf8, 0xf9].contains(&sync[1]) {
                return None;
            }
            return Some(MediaDetails {
                duration,
                creator: artist,
                ..MediaDetails::default()
            });
        }
    }
    None
}

fn take_vorbis_string<'a>(input: &mut &'a [u8]) -> Option<&'a [u8]> {
    let (size, rest) = input.split_at_checked(4)?;
    let (value, rest) = rest.split_at_checked(le32(size.try_into().ok()?) as usize)?;
    *input = rest;
    Some(value)
}

fn vorbis_artist(mut input: &[u8], allow_padding: bool) -> Option<Option<String>> {
    take_vorbis_string(&mut input)?;
    let (count, mut input) = input.split_at_checked(4)?;
    let count = le32(count.try_into().ok()?);
    if count > 4096 {
        return None;
    }
    let mut artist = None;
    let mut author = None;
    for _ in 0..count {
        let comment = std::str::from_utf8(take_vorbis_string(&mut input)?).ok()?;
        let (tag, value) = comment.split_once('=')?;
        let slot = if tag.eq_ignore_ascii_case("artist") {
            &mut artist
        } else if tag.eq_ignore_ascii_case("author") {
            &mut author
        } else {
            continue;
        };
        if slot.is_some() {
            return None;
        }
        *slot = Some(value.chars().take(500).collect::<String>());
    }
    if !(input.is_empty() || allow_padding && input.iter().all(|&byte| byte == 0)) {
        return None;
    }
    Some(artist.or(author))
}

const fn ogg_crc_table() -> [u32; 256] {
    let mut table = [0; 256];
    let mut index = 0;
    while index < table.len() {
        let mut value = (index as u32) << 24;
        let mut bit = 0;
        while bit < 8 {
            value = (value << 1)
                ^ if value & 0x8000_0000 != 0 {
                    0x04c1_1db7
                } else {
                    0
                };
            bit += 1;
        }
        table[index] = value;
        index += 1;
    }
    table
}

const OGG_CRC: [u32; 256] = ogg_crc_table();

fn opus_packet_samples(packet: &[u8]) -> Option<u64> {
    let toc = *packet.first()?;
    let config = toc >> 3;
    let per_frame = match config {
        0..=11 => [480, 960, 1920, 2880][usize::from(config % 4)],
        12..=15 => 480 << (config % 2),
        _ => 120 << (config % 4),
    };
    let frames = match toc & 3 {
        0 => 1,
        1 | 2 if packet.len() > 1 => 2,
        3 => u64::from(*packet.get(1)? & 63),
        _ => return None,
    };
    let samples = per_frame * frames;
    (1..=5760).contains(&samples).then_some(samples)
}

async fn opus(file: &mut File, length: u64) -> Option<MediaDetails> {
    if length > OGG_LIMIT {
        return None;
    }
    file.seek(SeekFrom::Start(0)).await.ok()?;
    let mut reader = BufReader::new(file);
    let mut body = Vec::new();
    let mut consumed = 0;
    let mut serial = 0;
    let mut pre_skip = 0;
    let mut samples = 0u64;
    for sequence in 0u32.. {
        let mut page = [0; 27];
        reader.read_exact(&mut page).await.ok()?;
        if &page[..5] != b"OggS\0" || le32(page[18..22].try_into().ok()?) != sequence {
            return None;
        }
        let granule = u64::from_le_bytes(page[6..14].try_into().ok()?);
        let stream = le32(page[14..18].try_into().ok()?);
        let expected = le32(page[22..26].try_into().ok()?);
        let flags = page[5];
        let mut sizes = [0; 255];
        let sizes = &mut sizes[..usize::from(page[26])];
        reader.read_exact(sizes).await.ok()?;
        if sizes.last().is_none_or(|&size| size == 255) {
            return None;
        }
        body.resize(sizes.iter().map(|&size| usize::from(size)).sum(), 0);
        consumed += 27 + sizes.len() as u64 + body.len() as u64;
        if consumed > length {
            return None;
        }
        reader.read_exact(&mut body).await.ok()?;
        page[22..26].fill(0);
        let actual = page
            .iter()
            .chain(sizes.iter())
            .chain(&body)
            .fold(0u32, |crc, &byte| {
                (crc << 8) ^ OGG_CRC[((crc >> 24) as u8 ^ byte) as usize]
            });
        if expected != actual || (sequence > 0 && serial != stream) {
            return None;
        }
        match sequence {
            0 if flags == 2
                && granule == 0
                && sizes == [19]
                && body.starts_with(b"OpusHead")
                && body[8] == 1
                && [1, 2].contains(&body[9])
                && body[18] == 0 =>
            {
                serial = stream;
                pre_skip = u64::from(le16(body[10..12].try_into().ok()?));
            }
            1 if flags == 0
                && granule == 0
                && sizes.iter().filter(|&&size| size < 255).count() == 1 =>
            {
                vorbis_artist(body.strip_prefix(b"OpusTags")?, true)?;
            }
            2.. if flags == 0 || flags == 4 => {
                let previous = samples;
                let mut packet_start = 0;
                let mut offset = 0;
                for &size in sizes.iter() {
                    offset += usize::from(size);
                    if size < 255 {
                        samples = samples
                            .checked_add(opus_packet_samples(&body[packet_start..offset])?)?;
                        packet_start = offset;
                    }
                }
                if flags == 0 && granule != samples {
                    return None;
                }
                // Some existing Ogg/Opus recordings end on a complete page without EOS.
                // Retain compatibility if every byte, checksum and sample count matched.
                if flags == 4 || consumed == length {
                    if consumed != length
                        || granule < previous
                        || granule > samples
                        || granule <= pre_skip
                    {
                        return None;
                    }
                    // Keep the legacy container-duration convention, including pre-skip.
                    return Some(MediaDetails {
                        duration: Some(granule as f64 / 48_000.0),
                        ..MediaDetails::default()
                    });
                }
            }
            _ => return None,
        }
    }
    None
}

async fn open(path: &Path) -> Option<(File, u64, [u8; 12])> {
    let mut file = File::open(path).await.ok()?;
    let metadata = file.metadata().await.ok()?;
    if !metadata.is_file() {
        return None;
    }
    let mut header = [0; 12];
    file.read_exact(&mut header).await.ok()?;
    Some((file, metadata.len(), header))
}

pub(crate) async fn inspect(path: &Path) -> Option<Inspection> {
    let (mut file, length, header) = open(path).await?;
    let (codec, details) = match &header[..4] {
        b"RIFF" => {
            let (info, tags) = wave(&mut file, length, header).await?;
            let codec = match info.bits {
                8 => "pcm_u8",
                16 => "pcm_s16le",
                24 => "pcm_s24le",
                32 => "pcm_s32le",
                _ => return None,
            };
            (
                codec,
                MediaDetails {
                    duration: Some(info.duration()),
                    creator: tags.artist,
                    ..MediaDetails::default()
                },
            )
        }
        b"fLaC" => ("flac", flac(&mut file, length).await?),
        b"OggS" => ("opus", opus(&mut file, length).await?),
        _ => return None,
    };
    let streams = vec![json!({"index": 0, "codec_type": "audio", "codec_name": codec})];
    Some((streams, details))
}

pub(crate) async fn convert_plain_wave(
    path: &Path,
    output: &Path,
    title: Option<&str>,
    cancel: &watch::Receiver<bool>,
) -> Result<bool> {
    let Some((mut file, length, header)) = open(path).await else {
        return Ok(false);
    };
    let Some((info, _)) = wave(&mut file, length, header).await else {
        return Ok(false);
    };
    if !info.plain {
        return Ok(false);
    }
    let mut tags = Vec::new();
    if let Some(title) = title {
        if title.len() > 4096 || title.contains('\0') {
            return Ok(false);
        }
        let title = title.replace(['\r', '\n'], " ");
        if !title.is_empty() {
            let size = title.len() as u32 + 1;
            let padded = size + size % 2;
            tags.extend_from_slice(b"LIST");
            tags.extend_from_slice(&(12 + padded).to_le_bytes());
            tags.extend_from_slice(b"INFOINAM");
            tags.extend_from_slice(&size.to_le_bytes());
            tags.extend_from_slice(title.as_bytes());
            tags.resize(20 + padded as usize, 0);
        }
    }
    let riff_overhead = 36 + tags.len() as u32;
    let out_alignment = info.channels * 2;
    let frames = info.bytes / u32::from(info.alignment);
    let Some(bytes) = frames
        .checked_mul(u32::from(out_alignment))
        .filter(|size| *size <= u32::MAX - riff_overhead)
    else {
        return Ok(false);
    };
    if *cancel.borrow() {
        return Err(process::cancelled());
    }
    file.seek(SeekFrom::Start(info.start)).await?;
    let mut out = create_output(output).await?;
    let result = async {
        let mut header = [0; 44];
        header[..12].copy_from_slice(b"RIFF\0\0\0\0WAVE");
        header[4..8].copy_from_slice(&(bytes + riff_overhead).to_le_bytes());
        header[12..22].copy_from_slice(b"fmt \x10\0\0\0\x01\0");
        header[22..24].copy_from_slice(&info.channels.to_le_bytes());
        header[24..28].copy_from_slice(&info.sample_rate.to_le_bytes());
        header[28..32]
            .copy_from_slice(&(info.sample_rate * u32::from(out_alignment)).to_le_bytes());
        header[32..34].copy_from_slice(&out_alignment.to_le_bytes());
        header[34..36].copy_from_slice(&16u16.to_le_bytes());
        header[36..40].copy_from_slice(b"data");
        header[40..44].copy_from_slice(&bytes.to_le_bytes());
        out.write_all(&header[..36]).await?;
        out.write_all(&tags).await?;
        out.write_all(&header[36..]).await?;
        let width = usize::from(info.bits / 8);
        let input_capacity = 65_536 / width * width;
        let mut input = vec![0; input_capacity];
        let mut converted = Vec::with_capacity(input_capacity / width * 2);
        let mut remaining = info.bytes as usize;
        let started = Instant::now();
        while remaining > 0 {
            check_conversion(cancel, started)?;
            let size = remaining.min(input_capacity);
            let block = &mut input[..size];
            file.read_exact(block).await?;
            if width == 2 {
                out.write_all(block).await?;
            } else {
                converted.clear();
                for sample in block.chunks_exact(width) {
                    if width == 1 {
                        converted.extend_from_slice(&[0, sample[0] ^ 0x80]);
                    } else {
                        converted.extend_from_slice(&sample[width - 2..]);
                    }
                }
                out.write_all(&converted).await?;
            }
            remaining -= size;
        }
        out.flush().await?;
        check_conversion(cancel, started)?;
        Ok(())
    }
    .await;
    finish_output(out, output, result).await
}

async fn create_output(output: &Path) -> Result<File> {
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(output)
        .await
        .map_err(|err| {
            if err.kind() == ErrorKind::AlreadyExists {
                AppError::new(
                    "FILE_EXISTS",
                    "Le fichier de conversion existe déjà. Il ne sera pas écrasé.",
                )
            } else {
                err.into()
            }
        })
}

fn check_conversion(cancel: &watch::Receiver<bool>, started: Instant) -> Result<()> {
    if *cancel.borrow() {
        return Err(process::cancelled());
    }
    if started.elapsed() > Duration::from_secs(3600) {
        return Err(AppError::new(
            "PROCESS_TIMEOUT",
            "Le moteur a dépassé le temps autorisé. Réessayez.",
        ));
    }
    Ok(())
}

async fn finish_output(out: File, output: &Path, result: Result<()>) -> Result<bool> {
    drop(out);
    if result.is_err() {
        let _ = tokio::fs::remove_file(output).await;
    }
    result.map(|()| true)
}

pub(crate) use flac_encode::convert_wave_to_flac;

#[cfg(test)]
mod tests {
    use super::*;

    fn ogg_page(sequence: u32, flags: u8, granule: u64, packet: &[u8]) -> Vec<u8> {
        let mut page = b"OggS\0".to_vec();
        page.push(flags);
        page.extend_from_slice(&granule.to_le_bytes());
        page.extend_from_slice(&9u32.to_le_bytes());
        page.extend_from_slice(&sequence.to_le_bytes());
        page.extend_from_slice(&[0, 0, 0, 0, 1, packet.len() as u8]);
        page.extend_from_slice(packet);
        let crc = page.iter().fold(0u32, |crc, &byte| {
            (crc << 8) ^ OGG_CRC[((crc >> 24) as u8 ^ byte) as usize]
        });
        page[22..26].copy_from_slice(&crc.to_le_bytes());
        page
    }

    #[tokio::test]
    async fn opus_ends_on_a_complete_checked_page_without_eos() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("padded.opus");
        let mut stream = ogg_page(0, 2, 0, b"OpusHead\x01\x01\x38\x01\x80\xbb\0\0\0\0\0");
        stream.extend(ogg_page(1, 0, 0, b"OpusTags\0\0\0\0\0\0\0\0\0\0\0"));
        stream.extend(ogg_page(2, 0, 960, &[0xf8, 0xff, 0xfe]));
        tokio::fs::write(&path, &stream).await.unwrap();
        let (tracks, details) = inspect(&path).await.unwrap();
        assert_eq!(tracks[0]["codec_name"], "opus");
        assert_eq!(details.duration, Some(0.02));

        stream.pop();
        tokio::fs::write(&path, stream).await.unwrap();
        assert!(inspect(&path).await.is_none());
    }
}
