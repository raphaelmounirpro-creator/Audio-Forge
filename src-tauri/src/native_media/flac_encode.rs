use super::{check_conversion, create_output, finish_output, open, wave, Wave};
use crate::error::Result;
use std::{io::SeekFrom, path::Path, time::Instant};
use tokio::{
    fs::File,
    io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt},
    sync::watch,
};

mod pcm_checksum;
use pcm_checksum::PcmChecksum;

const BLOCK: usize = 4096;

fn sample_rate_code(rate: u32) -> Option<u8> {
    // RFC 9639, Table 15. A rate code in each frame keeps the output streamable.
    [
        0, 88_200, 176_400, 192_000, 8_000, 16_000, 22_050, 24_000, 32_000, 44_100, 48_000, 96_000,
    ]
    .iter()
    .position(|&entry| entry == rate)
    .map(|index| index as u8)
}

pub(crate) async fn convert_wave_to_flac(
    input: &Path,
    output: &Path,
    title: Option<&str>,
    cancel: &watch::Receiver<bool>,
) -> Result<bool> {
    let Some((mut file, length, header)) = open(input).await else {
        return Ok(false);
    };
    let Some((format, tags)) = wave(&mut file, length, header).await else {
        return Ok(false);
    };
    let (Some(rate_code), Some(mut comments)) =
        (sample_rate_code(format.sample_rate), tags.comments)
    else {
        return Ok(false);
    };
    let depth_code = match format.bits {
        16 => 4,
        24 => 6,
        _ => return Ok(false),
    };
    if let Some(title) = title {
        if title.len() > 4096 || title.contains('\0') {
            return Ok(false);
        }
        comments.retain(|(key, _)| *key != "title");
        if !title.is_empty() {
            comments.push(("title", title.replace(['\r', '\n'], " ")));
        }
    }

    let started = Instant::now();
    check_conversion(cancel, started)?;
    file.seek(SeekFrom::Start(format.start)).await?;
    let mut out = create_output(output).await?;
    let result = encode(
        &mut file,
        &mut out,
        format,
        [rate_code, depth_code],
        &comments,
        cancel,
        started,
    )
    .await;
    finish_output(out, output, result).await
}

async fn encode(
    input: &mut File,
    output: &mut File,
    format: Wave,
    codes: [u8; 2],
    comments: &[(&str, String)],
    cancel: &watch::Receiver<bool>,
    started: Instant,
) -> Result<()> {
    let total = format.bytes / u32::from(format.alignment);
    let block_size = total.clamp(16, BLOCK as u32) as u16;
    let mut stream_info = [0u8; 34];
    stream_info[..2].copy_from_slice(&block_size.to_be_bytes());
    stream_info[2..4].copy_from_slice(&block_size.to_be_bytes());
    let packed = (u64::from(format.sample_rate) << 44)
        | (u64::from(format.channels - 1) << 41)
        | (u64::from(format.bits - 1) << 36)
        | u64::from(total);
    stream_info[10..18].copy_from_slice(&packed.to_be_bytes());

    let mut tags = Vec::new();
    let vendor = b"AudioForge";
    tags.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
    tags.extend_from_slice(vendor);
    tags.extend_from_slice(&(comments.len() as u32).to_le_bytes());
    for (key, value) in comments {
        tags.extend_from_slice(&((key.len() + 1 + value.len()) as u32).to_le_bytes());
        tags.extend_from_slice(key.as_bytes());
        tags.push(b'=');
        tags.extend_from_slice(value.as_bytes());
    }
    output.write_all(b"fLaC\0\0\0\x22").await?;
    output.write_all(&stream_info).await?;
    output.write_all(&[0x84]).await?;
    output
        .write_all(&(tags.len() as u32).to_be_bytes()[1..])
        .await?;
    output.write_all(&tags).await?;

    let alignment = usize::from(format.alignment);
    let mut bytes = vec![0u8; BLOCK * alignment];
    let mut channels = [Vec::with_capacity(BLOCK), Vec::with_capacity(BLOCK)];
    let mut scratch = Vec::with_capacity(BLOCK);
    let mut frame = Bits::new(BLOCK * alignment + 32);
    let mut remaining = total as usize;
    let mut frame_index = 0;
    let mut checksum = PcmChecksum::new();
    while remaining > 0 {
        check_conversion(cancel, started)?;
        let count = remaining.min(BLOCK);
        let input_block = &mut bytes[..count * alignment];
        input.read_exact(input_block).await?;
        checksum.update(input_block);
        let channels = &mut channels[..usize::from(format.channels)];
        for channel in channels.iter_mut() {
            channel.clear();
        }
        let width = usize::from(format.bits / 8);
        for samples in input_block.chunks_exact(alignment) {
            for (channel, value) in channels.iter_mut().zip(samples.chunks_exact(width)) {
                let sample = if width == 2 {
                    i32::from(i16::from_le_bytes([value[0], value[1]]))
                } else {
                    i32::from_le_bytes([0, value[0], value[1], value[2]]) >> 8
                };
                channel.push(sample);
            }
        }
        frame.bytes.clear();
        frame.bytes.extend_from_slice(&[
            0xff,
            0xf8,
            0x70 | codes[0],
            ((format.channels - 1) as u8) << 4 | codes[1] << 1,
        ]);
        push_frame_number(&mut frame.bytes, frame_index);
        frame
            .bytes
            .extend_from_slice(&((count - 1) as u16).to_be_bytes());
        frame.bytes.push(crc8(&frame.bytes));
        for samples in channels {
            subframe(&mut frame, samples, u32::from(format.bits), &mut scratch);
        }
        frame.pad();
        frame
            .bytes
            .extend_from_slice(&crc16(&frame.bytes).to_be_bytes());
        output.write_all(&frame.bytes).await?;
        frame_index += 1;
        remaining -= count;
    }
    output.seek(SeekFrom::Start(26)).await?;
    output.write_all(&checksum.finish()).await?;
    output.flush().await?;
    check_conversion(cancel, started)
}

fn push_frame_number(bytes: &mut Vec<u8>, number: u32) {
    if number < 0x80 {
        bytes.push(number as u8);
        return;
    }
    let groups = match number {
        ..=0x7ff => 2,
        ..=0x1f_ffff => 3,
        _ => 4,
    };
    bytes.push((0xffu8 << (8 - groups)) | (number >> (6 * (groups - 1))) as u8);
    for offset in (0..groups - 1).rev() {
        bytes.push(0x80 | ((number >> (offset * 6)) as u8 & 0x3f));
    }
}

struct Bits {
    bytes: Vec<u8>,
    pending: u64,
    length: u32,
}

impl Bits {
    fn new(capacity: usize) -> Self {
        Self {
            bytes: Vec::with_capacity(capacity),
            pending: 0,
            length: 0,
        }
    }

    fn push(&mut self, value: u32, bits: u32) {
        self.pending = (self.pending << bits) | (u64::from(value) & ((1u64 << bits) - 1));
        self.length += bits;
        while self.length >= 8 {
            self.length -= 8;
            self.bytes.push((self.pending >> self.length) as u8);
        }
        self.pending &= (1u64 << self.length) - 1;
    }

    fn unary(&mut self, mut zeros: u32) {
        while zeros >= 32 {
            self.push(0, 32);
            zeros -= 32;
        }
        self.push(1, zeros + 1);
    }

    fn pad(&mut self) {
        if self.length > 0 {
            self.push(0, 8 - self.length);
        }
    }
}

fn folded_residuals(samples: &[i32], order: usize, out: &mut Vec<u32>) {
    out.clear();
    match order {
        1 => out.extend(samples.windows(2).map(|v| fold_signed(v[1] - v[0]))),
        2 => out.extend(
            samples
                .windows(3)
                .map(|v| fold_signed(v[2] - 2 * v[1] + v[0])),
        ),
        _ => unreachable!(),
    }
}

fn fold_signed(value: i32) -> u32 {
    ((value << 1) ^ (value >> 31)) as u32
}

fn subframe(bits: &mut Bits, samples: &[i32], depth: u32, scratch: &mut Vec<u32>) {
    if samples.iter().all(|&sample| sample == samples[0]) {
        bits.push(0, 8); // constant
        bits.push(samples[0] as u32, depth);
        return;
    }
    let mut cost = samples.len() as u64 * u64::from(depth);
    let mut prediction = None;
    for order in 1..=2 {
        if samples.len() <= order {
            break;
        }
        folded_residuals(samples, order, scratch);
        for parameter in 0..=14 {
            let quotient_cost: u64 = scratch
                .iter()
                .map(|value| u64::from(value >> parameter))
                .sum();
            let rice_cost = 10
                + order as u64 * u64::from(depth)
                + (scratch.len() as u64) * u64::from(parameter + 1)
                + quotient_cost;
            if rice_cost < cost {
                cost = rice_cost;
                prediction = Some((order, parameter));
            }
        }
    }
    if let Some((order, parameter)) = prediction {
        bits.push((8 + order as u32) << 1, 8); // fixed predictor, no wasted bits
        for &sample in &samples[..order] {
            bits.push(sample as u32, depth);
        }
        bits.push(0, 6); // Rice method 0, one partition
        bits.push(parameter, 4);
        folded_residuals(samples, order, scratch);
        for &value in scratch.iter() {
            bits.unary(value >> parameter);
            bits.push(value, parameter);
        }
    } else {
        bits.push(2, 8); // verbatim
        for &sample in samples {
            bits.push(sample as u32, depth);
        }
    }
}

fn crc8(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |crc, byte| {
        let mut value = crc ^ byte;
        for _ in 0..8 {
            value = (value << 1) ^ if value & 0x80 != 0 { 0x07 } else { 0 };
        }
        value
    })
}

fn crc16(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0u16, |crc, &byte| {
        let mut value = crc ^ (u16::from(byte) << 8);
        for _ in 0..8 {
            value = (value << 1) ^ if value & 0x8000 != 0 { 0x8005 } else { 0 };
        }
        value
    })
}
