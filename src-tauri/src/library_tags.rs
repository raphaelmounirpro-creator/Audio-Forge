use crate::{
    error::{AppError, Result},
    mp3_tags,
};
use lofty::{
    config::{ParseOptions, WriteOptions},
    file::{FileType, TaggedFile, TaggedFileExt},
    picture::{MimeType, Picture, PictureType},
    probe::Probe,
    tag::{Accessor, Tag, TagExt, TagType},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{File, OpenOptions},
    hash::{DefaultHasher, Hash, Hasher},
    io::{BufReader, Read, Seek},
    path::Path,
};
use tempfile::NamedTempFile;

const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;
const EXTENSIONS: &[&str] = &["mp3", "flac", "m4a", "opus", "ogg", "wav"];

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TagPreview {
    title: Option<String>,
    artist: Option<String>,
    cover: Option<String>,
    has_cover: bool,
    revision: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CoverEdit {
    path: String,
    fingerprint: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Edit {
    pub revision: String,
    pub title: Option<String>,
    pub artist: Option<String>,
    cover: Option<CoverEdit>,
}

pub(crate) fn fingerprint(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn changed() -> AppError {
    AppError::new(
        "FILE_CHANGED",
        "Le fichier a changé depuis l’aperçu. Fermez l’éditeur et ouvrez-le à nouveau.",
    )
}

fn invalid_tags() -> AppError {
    AppError::new(
        "INVALID_TAGS",
        "Impossible de lire ou d’écrire les métadonnées de ce fichier.",
    )
}

fn open(path: &Path) -> Result<File> {
    crate::security::local_file(path, EXTENSIONS)?;
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Deny writes until the temporary copy has replaced the original.
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ};
        options.share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE);
    }
    let file = options.open(path)?;
    if file.metadata()?.len() > MAX_FILE_BYTES {
        return Err(AppError::new(
            "FILE_TOO_LARGE",
            "La retouche est limitée aux fichiers de 256 Mio.",
        ));
    }
    Ok(file)
}

fn revision(file: &File) -> Result<String> {
    let metadata = file.metadata()?;
    let handle = same_file::Handle::from_file(file.try_clone()?)?;
    let mut hasher = DefaultHasher::new();
    handle.hash(&mut hasher);
    metadata.len().hash(&mut hasher);
    metadata.modified()?.hash(&mut hasher);
    Ok(format!("{:016x}", hasher.finish()))
}

fn read(file: &mut File) -> Result<TaggedFile> {
    file.rewind()?;
    let tagged = Probe::new(BufReader::new(file))
        .options(ParseOptions::new().read_properties(false))
        .guess_file_type()?
        .read()
        .map_err(|_| invalid_tags())?;
    if !matches!(
        tagged.file_type(),
        FileType::Mpeg
            | FileType::Flac
            | FileType::Mp4
            | FileType::Opus
            | FileType::Vorbis
            | FileType::Wav
    ) {
        return Err(invalid_tags());
    }
    Ok(tagged)
}

fn cover_index(tag: &Tag, file_type: FileType) -> Option<usize> {
    tag.pictures().iter().position(|picture| {
        picture.pic_type() == PictureType::CoverFront
            || (file_type == FileType::Mp4 && picture.pic_type() == PictureType::Other)
    })
}

pub(crate) fn preview(path: &Path) -> Result<TagPreview> {
    let mut file = open(path)?;
    let revision = revision(&file)?;
    let tagged = read(&mut file)?;
    let primary = tagged.primary_tag();
    let tags = || primary.into_iter().chain(tagged.tags());
    let picture =
        primary.and_then(|tag| cover_index(tag, tagged.file_type()).map(|i| &tag.pictures()[i]));
    Ok(TagPreview {
        title: tags()
            .find_map(|tag| tag.title())
            .map(|text| text.into_owned()),
        artist: tags()
            .find_map(|tag| tag.artist())
            .map(|text| text.into_owned()),
        cover: picture
            .filter(|image| image.data().len() <= mp3_tags::IMAGE_LIMIT)
            .and_then(|image| mp3_tags::data_url(image.data()).ok()),
        has_cover: picture.is_some(),
        revision,
    })
}

fn clean(value: &mut Option<String>, required: bool) -> Result<()> {
    if let Some(text) = value {
        *text = text.trim().to_owned();
        if (required && text.is_empty())
            || text.chars().count() > 500
            || text.chars().any(char::is_control)
        {
            return Err(AppError::new(
                "INVALID_TAGS",
                "Indiquez un titre non vide et limitez le titre et l’artiste à 500 caractères.",
            ));
        }
    }
    Ok(())
}

fn new_picture(cover: &CoverEdit, file_type: FileType) -> Result<Picture> {
    let (_, bytes) = mp3_tags::read_local(Path::new(&cover.path))?;
    if fingerprint(&bytes) != cover.fingerprint {
        return Err(AppError::new(
            "IMAGE_CHANGED",
            "L’image a changé depuis l’aperçu. Sélectionnez-la à nouveau.",
        ));
    }
    let (mime, _) = mp3_tags::image_type(&bytes).ok_or_else(invalid_tags)?;
    if file_type == FileType::Mp4 && mime == "image/webp" {
        return Err(AppError::new(
            "INVALID_MEDIA",
            "Pour une pochette M4A, choisissez une image JPEG ou PNG.",
        ));
    }
    Ok(Picture::new_unchecked(
        PictureType::CoverFront,
        Some(MimeType::from_str(mime)),
        Some("Pochette".into()),
        bytes,
    ))
}

/// Keep the original open and untouched while writing tags to a sibling file.
pub(crate) struct StagedEdit {
    source: File,
    temp: NamedTempFile,
}

pub(crate) fn stage(path: &Path, edit: &mut Edit) -> Result<StagedEdit> {
    clean(&mut edit.title, true)?;
    clean(&mut edit.artist, false)?;
    let mut source = open(path)?;
    if revision(&source)? != edit.revision {
        return Err(changed());
    }
    let mut tagged = read(&mut source)?;
    let file_type = tagged.file_type();
    let tag_type = tagged.primary_tag_type();
    let mut tag = tagged
        .remove(tag_type)
        .unwrap_or_else(|| Tag::new(tag_type));
    if let Some(title) = &edit.title {
        tag.set_title(title.clone());
    }
    if let Some(artist) = &edit.artist {
        if artist.is_empty() {
            tag.remove_artist();
        } else {
            tag.set_artist(artist.clone());
        }
    }
    if let Some(cover) = &edit.cover {
        let picture = new_picture(cover, file_type)?;
        if let Some(index) = cover_index(&tag, file_type) {
            tag.set_picture(index, picture);
        } else {
            tag.push_picture(picture);
        }
    }
    source.rewind()?;
    let mut header = [0; 4];
    let id3v23 = tag_type == TagType::Id3v2
        && file_type == FileType::Mpeg
        && (source.read(&mut header)? != header.len() || &header != b"ID3\x04");
    if id3v23 {
        // An empty APIC description serialized as UTF-16 needs more than one NUL byte.
        // Give older, unlabelled images a description before Lofty serializes them.
        for index in 0..tag.pictures().len() {
            let image = &tag.pictures()[index];
            if image.description().is_none_or(str::is_empty) {
                let mut image = image.clone();
                image.set_description(Some("Pochette".into()));
                tag.set_picture(index, image);
            }
        }
    }
    source.rewind()?;
    let mut temp = NamedTempFile::new_in(path.parent().ok_or_else(invalid_tags)?)?;
    std::io::copy(&mut source, temp.as_file_mut())?;
    temp.as_file_mut().rewind()?;
    tag.save_to(temp.as_file_mut(), WriteOptions::new().use_id3v23(id3v23))
        .map_err(|_| invalid_tags())?;
    // Refuse the replacement if the newly serialized tag cannot be read back.
    read(temp.as_file_mut())?;
    temp.as_file().sync_all()?;
    Ok(StagedEdit { source, temp })
}

impl StagedEdit {
    pub(crate) fn commit(self, path: &Path, expected: &str) -> Result<()> {
        // Verify that the name still refers to the same unchanged file.
        if revision(&self.source)? != expected || revision(&open(path)?)? != expected {
            return Err(changed());
        }
        replace(self.temp, path)
    }
}

#[cfg(windows)]
fn replace(temp: NamedTempFile, path: &Path) -> Result<()> {
    use std::{os::windows::ffi::OsStrExt, ptr::null_mut};
    use windows_sys::Win32::Storage::FileSystem::ReplaceFileW;
    let temp = temp.into_temp_path(); // close the temporary file before replacing
    let recovery = tempfile::Builder::new()
        .prefix(".audioforge-retouche-")
        .tempdir_in(path.parent().ok_or_else(invalid_tags)?)?;
    let backup = recovery
        .path()
        .join(path.file_name().ok_or_else(invalid_tags)?);
    let wide = |path: &Path| {
        path.as_os_str()
            .encode_wide()
            .chain([0])
            .collect::<Vec<_>>()
    };
    // Keep an on-volume backup through the Windows replacement, including partial failures.
    let result = unsafe {
        ReplaceFileW(
            wide(path).as_ptr(),
            wide(&temp).as_ptr(),
            wide(&backup).as_ptr(),
            0,
            null_mut(),
            null_mut(),
        )
    };
    if result == 0 {
        let error = std::io::Error::last_os_error();
        if backup.exists() {
            let location = recovery.keep();
            return Err(AppError::new(
                "TAG_REPLACE_FAILED",
                format!(
                    "La retouche a échoué. Le fichier d’origine est conservé dans « {} ».",
                    location.display()
                ),
            ));
        }
        return Err(error.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edit(revision: String) -> Edit {
        Edit {
            revision,
            title: Some("Titre corrigé".into()),
            artist: Some("Artiste corrigé".into()),
            cover: None,
        }
    }

    #[test]
    fn wave_edit_preserves_pcm_and_rejects_an_old_preview() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("piste.wav");
        let samples = [1u8, 2, 3, 4, 5, 6, 7, 8];
        let mut wave = b"RIFF\x2c\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x40\x1f\0\0\x80\x3e\0\0\x02\0\x10\0data\x08\0\0\0".to_vec();
        wave.extend(samples);
        std::fs::write(&path, wave).unwrap();
        let mut initial = Tag::new(lofty::tag::TagType::Id3v2);
        initial.set_album("Album conservé".into());
        initial
            .save_to_path(&path, WriteOptions::default())
            .unwrap();

        let mut edit = edit(preview(&path).unwrap().revision);
        let staged = stage(&path, &mut edit).unwrap();
        assert_eq!(preview(&path).unwrap().title, None);
        staged.commit(&path, &edit.revision).unwrap();
        let tags = preview(&path).unwrap();
        assert_eq!(tags.title.as_deref(), Some("Titre corrigé"));
        assert_eq!(tags.artist.as_deref(), Some("Artiste corrigé"));
        let bytes = std::fs::read(&path).unwrap();
        let pcm = bytes.windows(4).position(|bytes| bytes == b"data").unwrap() + 8;
        assert_eq!(&bytes[pcm..pcm + samples.len()], samples);
        let tagged = read(&mut open(&path).unwrap()).unwrap();
        assert_eq!(
            tagged.primary_tag().unwrap().album().as_deref(),
            Some("Album conservé")
        );
        assert_eq!(stage(&path, &mut edit).err().unwrap().code, "FILE_CHANGED");
        assert_eq!(directory.path().read_dir().unwrap().count(), 1);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "utilise FFmpeg local vérifié, sans accès réseau"]
    fn round_trip_audio_and_covers_in_all_formats() {
        use std::{ffi::OsStr, process::Command};

        let tools =
            crate::tools::Tools::load(Path::new(env!("CARGO_MANIFEST_DIR")).join("binaries"));
        let ffmpeg = tools.verified("ffmpeg").unwrap();
        let directory = tempfile::tempdir().unwrap();
        let run = |args: &[&OsStr]| {
            let result = Command::new(&ffmpeg)
                .args(["-nostdin", "-v", "error"])
                .args(args)
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{}",
                String::from_utf8_lossy(&result.stderr)
            );
            result.stdout
        };
        let cover = directory.path().join("pochette.png");
        let args = [
            "-f",
            "lavfi",
            "-i",
            "color=c=red:s=16x16",
            "-frames:v",
            "1",
            "-threads",
            "1",
        ];
        run(&args
            .iter()
            .map(OsStr::new)
            .chain([cover.as_os_str()])
            .collect::<Vec<_>>());
        let cover_bytes = std::fs::read(&cover).unwrap();

        for (extension, codec) in [
            ("mp3", "libmp3lame"),
            ("flac", "flac"),
            ("m4a", "aac"),
            ("opus", "libopus"),
            ("ogg", "libvorbis"),
            ("wav", "pcm_s16le"),
        ] {
            let path = directory.path().join(format!("test.{extension}"));
            let args = [
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=1",
                "-c:a",
                codec,
            ];
            run(&args
                .iter()
                .map(OsStr::new)
                .chain([path.as_os_str()])
                .collect::<Vec<_>>());
            let mut initial = Tag::new(read(&mut open(&path).unwrap()).unwrap().primary_tag_type());
            initial.set_album("Album conservé".into());
            initial
                .save_to_path(&path, WriteOptions::new().use_id3v23(extension == "mp3"))
                .unwrap();
            let audio_hash = || {
                run(&[
                    OsStr::new("-i"),
                    path.as_os_str(),
                    OsStr::new("-map"),
                    OsStr::new("0:a:0"),
                    OsStr::new("-c:a"),
                    OsStr::new("copy"),
                    OsStr::new("-f"),
                    OsStr::new("streamhash"),
                    OsStr::new("-"),
                ])
            };
            let before = audio_hash();
            let mut edit = edit(preview(&path).unwrap().revision);
            edit.cover = Some(CoverEdit {
                path: cover.display().to_string(),
                fingerprint: fingerprint(&cover_bytes),
            });
            stage(&path, &mut edit)
                .unwrap_or_else(|error| panic!("{extension}: {error}"))
                .commit(&path, &edit.revision)
                .unwrap();
            let result = preview(&path).unwrap_or_else(|error| {
                panic!(
                    "{extension}: {error} ({:?})",
                    Probe::open(&path).unwrap().read().err()
                )
            });
            assert_eq!(
                result.title.as_deref(),
                Some("Titre corrigé"),
                "{extension}"
            );
            assert_eq!(
                result.artist.as_deref(),
                Some("Artiste corrigé"),
                "{extension}"
            );
            assert_eq!(
                result.cover,
                Some(mp3_tags::data_url(&cover_bytes).unwrap()),
                "{extension}"
            );
            let tagged = read(&mut open(&path).unwrap()).unwrap();
            assert_eq!(
                tagged.primary_tag().unwrap().album().as_deref(),
                Some("Album conservé"),
                "{extension}"
            );
            assert_eq!(before, audio_hash(), "{extension}");
        }
    }
}

#[cfg(not(windows))]
fn replace(temp: NamedTempFile, path: &Path) -> Result<()> {
    temp.persist(path).map_err(AppError::internal)?;
    Ok(())
}
