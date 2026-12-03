use crate::error::{AppError, Result};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
};

pub const MAX_EXPORT_TRACKS: usize = 5000;

pub(crate) struct Track {
    pub path: PathBuf,
    pub title: String,
    pub duration: Option<f64>,
}

pub(crate) fn write(path: &Path, tracks: &[Track]) -> Result<()> {
    let invalid = || AppError::new("INVALID_PATH", "Choisissez un nouveau fichier local .m3u8.");
    let parent = path.parent().and_then(Path::to_str).ok_or_else(invalid)?;
    let root = crate::security::destination(parent)?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(invalid)?;
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("m3u8"))
        || name.contains(':')
        || name.chars().any(char::is_control)
        || crate::security::sanitize_name(name) != name
    {
        return Err(invalid());
    }

    let mut text = String::from("#EXTM3U\r\n");
    for track in tracks {
        let title: String = track
            .title
            .chars()
            .map(|ch| if ch.is_control() { ' ' } else { ch })
            .collect();
        let seconds = track
            .duration
            .filter(|s| s.is_finite() && *s >= 0.0)
            .map_or(-1, |s| s.round() as i64);
        let entry = if let Ok(relative) = track.path.strip_prefix(&root) {
            let relative = relative.to_str().ok_or_else(invalid)?;
            format!("./{}", relative.replace(std::path::MAIN_SEPARATOR, "/"))
        } else {
            let absolute = track.path.to_str().ok_or_else(invalid)?;
            // Windows readers generally expect drive paths without this Win32 prefix.
            absolute
                .strip_prefix(r"\\?\")
                .unwrap_or(absolute)
                .to_owned()
        };
        if entry.chars().any(char::is_control) {
            return Err(invalid());
        }
        text.push_str(&format!("#EXTINF:{seconds},{title}\r\n{entry}\r\n"));
    }

    let output = root.join(name);
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&output)
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                AppError::new(
                    "PLAYLIST_EXISTS",
                    "Ce fichier existe déjà. Choisissez un autre nom pour la playlist.",
                )
            } else {
                error.into()
            }
        })?;
    let result = file
        .write_all(text.as_bytes())
        .and_then(|()| file.sync_all());
    drop(file);
    if result.is_err() {
        let _ = fs::remove_file(output);
    }
    result.map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_ordered_utf8_and_preserves_existing_file() {
        let directory = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(directory.path()).unwrap();
        let output = root.join("Ma playlist.m3u8");
        let tracks = [
            Track {
                path: root.join("#Été.mp3"),
                title: "Été\n2026".into(),
                duration: Some(12.5),
            },
            Track {
                path: root.join("Autre.flac"),
                title: "Autre".into(),
                duration: None,
            },
        ];
        write(&output, &tracks).unwrap();
        let original = fs::read_to_string(&output).unwrap();
        assert_eq!(
            original,
            "#EXTM3U\r\n#EXTINF:13,Été 2026\r\n./#Été.mp3\r\n#EXTINF:-1,Autre\r\n./Autre.flac\r\n"
        );
        assert_eq!(write(&output, &tracks).unwrap_err().code, "PLAYLIST_EXISTS");
        assert_eq!(fs::read_to_string(output).unwrap(), original);
    }
}
