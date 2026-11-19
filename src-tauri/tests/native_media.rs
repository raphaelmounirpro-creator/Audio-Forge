#![cfg(feature = "native-media-tests")]
use audioforge_lib::{domain::DownloadRequest, engine, process, tools::Tools};
use std::{path::PathBuf, time::Duration};

#[tokio::test]
#[cfg(windows)]
#[ignore = "télécharge un média public CC0 depuis Wikimedia Commons"]
async fn network_wikimedia_download_reaches_persistent_history() {
    // CC0, Ryan Junell et Creative Commons, URL stable du fichier original.
    let url = "https://upload.wikimedia.org/wikipedia/commons/3/38/CC_BY-SA_video_bumper.webm";
    let root = tempfile::tempdir().unwrap();
    let original_tools = Tools::load(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("binaries"));
    let converters = root.path().join("converters");
    std::fs::create_dir(&converters).unwrap();
    for name in ["ffmpeg", "ffprobe"] {
        let binary = original_tools.verified(name).unwrap();
        let destination = converters.join(format!("{name}.exe"));
        if std::fs::hard_link(&binary, &destination).is_err() {
            std::fs::copy(binary, destination).unwrap();
        }
    }
    let tools = Tools::load(converters);
    assert!(tools.verified("yt-dlp").is_err());
    assert!(tools.verified("deno").is_err());
    verify_commons_audio_queue(
        tools,
        root.path(),
        url,
        "CC_BY-SA_video_bumper",
        "webm",
        "mka",
    )
    .await;
}

#[tokio::test]
#[cfg(windows)]
#[ignore = "télécharge un fichier Opus CC0 depuis Wikimedia Commons"]
async fn network_wikimedia_opus_reaches_history_without_any_media_tools() {
    // CC0, Arlo Barnes.
    let url = "https://upload.wikimedia.org/wikipedia/commons/a/ad/Inherently_funny_word.opus";
    let root = tempfile::tempdir().unwrap();
    let tools = Tools::load(root.path().join("no-executables"));
    for name in ["yt-dlp", "deno", "ffmpeg", "ffprobe"] {
        assert!(tools.verified(name).is_err());
    }
    let path = verify_commons_audio_queue(
        tools,
        root.path(),
        url,
        "Inherently_funny_word",
        "opus",
        "opus",
    )
    .await;
    use sha2::{Digest, Sha256};
    let bytes = std::fs::read(path).unwrap();
    assert_eq!(bytes.len(), 900_394);
    assert_eq!(
        format!("{:x}", Sha256::digest(bytes)),
        "e4730fe66ec7d576d83052ea92c7997eaae3f51976284a324f81469f849edffe"
    );
}

#[cfg(windows)]
async fn verify_commons_audio_queue(
    tools: Tools,
    root: &std::path::Path,
    url: &str,
    title: &str,
    input_ext: &str,
    output_ext: &str,
) -> PathBuf {
    use audioforge_lib::{
        domain::{Settings, Status},
        queue::Queue,
        storage::Storage,
    };
    let database = root.join("audioforge.sqlite");
    let destination = root.display().to_string();
    let (_tx, mut cancel) = tokio::sync::watch::channel(false);
    let media = engine::analyze(&tools, url, 1, &mut cancel).await.unwrap();
    assert!(!media.is_playlist);
    assert_eq!(media.title, title);
    assert_eq!(media.formats[0].ext, input_ext);
    let queue = Queue::new(
        Storage::open(&database).unwrap(),
        tools.clone(),
        Settings {
            destination: destination.clone(),
            audio_format: "mp3".into(),
            video_format: "mp4".into(),
            mp3_bitrate: 192,
            concurrency: 1,
            metadata: true,
        },
        |_| {},
    )
    .unwrap();
    queue.remember_analysis(&media).unwrap();
    let request = DownloadRequest {
        url: url.into(),
        title: media.title,
        kind: "audio".into(),
        format: "original".into(),
        quality: 0,
        bitrate: 192,
        destination,
        metadata: true,
    };
    let task_id = queue.enqueue(request.clone(), false).unwrap().id;
    queue.start();
    let task = tokio::time::timeout(Duration::from_secs(90), async {
        loop {
            let task = queue.tasks().unwrap().remove(0);
            if task.status.terminal() {
                break task;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await
    .expect("temps maximal du téléchargement dépassé");
    assert_eq!(task.status, Status::Completed, "{:?}", task.error);
    let path = queue.path(&task_id).unwrap();
    assert_eq!(path.extension().unwrap(), output_ext);
    engine::validate_output(&tools, &path, &request, &mut cancel)
        .await
        .unwrap();
    let reopened = Storage::open(&database).unwrap().tasks().unwrap().remove(0);
    assert_eq!(reopened.id, task_id);
    assert_eq!(reopened.status, Status::Completed);
    assert_eq!(reopened.path, task.path);
    path
}

#[tokio::test]
async fn native_service_converts_and_validates_all_audio_formats() {
    let tools = Tools::load(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("binaries"));
    let root = tempfile::tempdir().unwrap();
    let no_tools = Tools::load(root.path().join("no-executables"));
    let source = root.path().join("source.wav");
    let (_tx, mut cancel) = tokio::sync::watch::channel(false);
    let args = [
        "-nostdin",
        "-hide_banner",
        "-loglevel",
        "error",
        "-n",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=0.5",
        "-c:a",
        "pcm_s16le",
        &source.display().to_string(),
    ]
    .map(String::from);
    process::run(
        &tools.verified("ffmpeg").unwrap(),
        &args,
        None,
        &mut cancel,
        Duration::from_secs(20),
        |_| {},
    )
    .await
    .unwrap();
    for format in ["mp3", "m4a", "opus", "flac", "wav"] {
        let work = root.path().join(format);
        std::fs::create_dir(&work).unwrap();
        let request = DownloadRequest {
            url: "https://vimeo.com/1".into(),
            title: "Essai local é".into(),
            kind: "audio".into(),
            format: format.into(),
            quality: 0,
            bitrate: 192,
            destination: root.path().display().to_string(),
            metadata: true,
        };
        let path = engine::convert(&tools, &source, &request, &work, &mut cancel)
            .await
            .unwrap();
        assert!(std::fs::metadata(&path).unwrap().len() > 0);
        engine::probe(&tools, &path, &mut cancel).await.unwrap();
        if matches!(format, "opus" | "flac" | "wav") {
            let report = engine::validate_output(&no_tools, &path, &request, &mut cancel)
                .await
                .unwrap();
            let args = [
                "-v",
                "error",
                "-show_entries",
                "format=duration",
                "-of",
                "json",
                &path.display().to_string(),
            ]
            .map(String::from);
            let legacy = process::run(
                &tools.verified("ffprobe").unwrap(),
                &args,
                None,
                &mut cancel,
                Duration::from_secs(20),
                |_| {},
            )
            .await
            .unwrap();
            let legacy: serde_json::Value = serde_json::from_str(&legacy).unwrap();
            let duration: f64 = legacy["format"]["duration"]
                .as_str()
                .unwrap()
                .parse()
                .unwrap();
            assert!(
                (report.duration.unwrap() - duration).abs() < 0.000_001,
                "{format}"
            );
        }
        let before = std::fs::read(&path).unwrap();
        let duplicate = engine::convert(&tools, &source, &request, &work, &mut cancel)
            .await
            .unwrap_err();
        assert_eq!(duplicate.code, "FILE_EXISTS");
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }
}

#[tokio::test]
async fn native_pcm_conversion_reaches_history_without_media_executables() {
    use audioforge_lib::{
        domain::{OutputOptions, Settings, Status},
        queue::Queue,
        storage::Storage,
    };
    let root = tempfile::tempdir().unwrap();
    let database = root.path().join("tasks.sqlite");
    let source = root.path().join("source.wav");
    let mut input = b"RIFF\x28\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
    input.extend_from_slice(&8_000u32.to_le_bytes());
    input.extend_from_slice(&8_000u32.to_le_bytes());
    input.extend_from_slice(b"\x01\0\x08\0data\x04\0\0\0\0\x40\x80\xff");
    std::fs::write(&source, &input).unwrap();
    let destination = root.path().display().to_string();
    let tools = Tools::load(root.path().join("no-executables"));
    assert!(tools.verified("ffprobe").is_err());
    assert!(tools.verified("ffmpeg").is_err());
    let queue = Queue::new(
        Storage::open(&database).unwrap(),
        tools,
        Settings {
            destination: destination.clone(),
            audio_format: "wav".into(),
            video_format: "mp4".into(),
            mp3_bitrate: 192,
            concurrency: 1,
            metadata: false,
        },
        |_| {},
    )
    .unwrap();
    let queued = queue
        .enqueue_local(
            OutputOptions {
                kind: "audio".into(),
                format: "wav".into(),
                quality: 0,
                bitrate: 192,
                destination,
                metadata: true,
            },
            &source,
        )
        .unwrap();
    queue.start();
    let task = tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let task = queue.tasks().unwrap().remove(0);
            if task.status.terminal() {
                break task;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(task.status, Status::Completed, "{:?}", task.error);
    assert_eq!(task.details.duration, Some(4.0 / 8_000.0));
    let output = std::fs::read(queue.path(&queued.id).unwrap()).unwrap();
    assert_eq!(&output[34..36], &[16, 0]);
    assert_eq!(&output[36..40], b"LIST");
    assert_eq!(&output[44..52], b"INFOINAM");
    assert_eq!(&output[56..63], b"source\0");
    assert_eq!(&output[64..68], b"data");
    assert_eq!(&output[72..], &[0, 128, 0, 192, 0, 0, 0, 127]);
    assert_eq!(std::fs::read(&source).unwrap(), input);
    let restored = Storage::open(&database).unwrap().tasks().unwrap().remove(0);
    assert_eq!(restored.id, queued.id);
    assert_eq!(restored.status, Status::Completed);
}

#[tokio::test]
async fn native_flac_roundtrips_pcm_and_tags_without_media_executables() {
    let tools = Tools::load(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("binaries"));
    let root = tempfile::tempdir().unwrap();
    let no_tools = Tools::load(root.path().join("no-executables"));
    let (sender, mut cancel) = tokio::sync::watch::channel(false);

    for (bits, channels, rate, expected_md5) in [
        (16u16, 1u16, 44_100u32, "ed0f6b89c7e658078db82bc96ae236ac"),
        (24, 2, 48_000, "bed8a2871bcec3e991db30b2ec77cdbc"),
    ] {
        let work = root.path().join(bits.to_string());
        std::fs::create_dir(&work).unwrap();
        let width = usize::from(bits / 8);
        let alignment = channels * (bits / 8);
        let title = "Essai FLAC été";
        let frames = 4096 * 3 + 23;
        let mut pcm = Vec::new();
        for index in 0..frames {
            for channel in 0..u32::from(channels) {
                let sample = match index / 4096 {
                    0 => 0,
                    1 => index as i32 - 5800 * (channel as i32 + 1),
                    _ => (index ^ channel).wrapping_mul(0x9e37_79b9).rotate_left(17) as i32,
                };
                pcm.extend_from_slice(&sample.to_le_bytes()[..width]);
            }
        }
        // IART and INAM are preserved as Vorbis comments. The output option replaces INAM.
        let info = b"INFOIART\x08\0\0\0Artiste\0INAM\x07\0\0\0Source\0\0";
        let mut wav = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
        let (fmt_length, encoding) = if bits == 24 {
            (40u32, 0xfffeu16)
        } else {
            (16, 1)
        };
        wav.extend_from_slice(&fmt_length.to_le_bytes());
        wav.extend_from_slice(&encoding.to_le_bytes());
        wav.extend_from_slice(&channels.to_le_bytes());
        wav.extend_from_slice(&rate.to_le_bytes());
        wav.extend_from_slice(&(rate * u32::from(alignment)).to_le_bytes());
        wav.extend_from_slice(&alignment.to_le_bytes());
        wav.extend_from_slice(&bits.to_le_bytes());
        if bits == 24 {
            wav.extend_from_slice(b"\x16\0\x18\0\x03\0\0\0");
            wav.extend_from_slice(b"\x01\0\0\0\0\0\x10\0\x80\0\0\xaa\0\x38\x9b\x71");
        }
        wav.extend_from_slice(b"LIST");
        wav.extend_from_slice(&(info.len() as u32).to_le_bytes());
        wav.extend_from_slice(info);
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&(pcm.len() as u32).to_le_bytes());
        wav.extend_from_slice(&pcm);
        let riff_length = (wav.len() as u32) - 8;
        wav[4..8].copy_from_slice(&riff_length.to_le_bytes());
        let source = work.join("source.wav");
        std::fs::write(&source, &wav).unwrap();
        let request = DownloadRequest {
            url: String::new(),
            title: title.into(),
            kind: "audio".into(),
            format: "flac".into(),
            quality: 0,
            bitrate: 192,
            destination: work.display().to_string(),
            metadata: true,
        };
        let output = engine::convert_local(&no_tools, &source, &request, &work, &mut cancel)
            .await
            .unwrap();
        let report = engine::validate_output(&no_tools, &output, &request, &mut cancel)
            .await
            .unwrap();
        assert_eq!(report.creator.as_deref(), Some("Artiste"));
        assert_eq!(report.duration, Some(f64::from(frames) / f64::from(rate)));
        let encoded = std::fs::read(&output).unwrap();
        assert!(encoded.len() < pcm.len(), "compressed FLAC");
        let md5 = encoded[26..42]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        assert_eq!(md5, expected_md5);

        let raw = work.join("decoded.pcm");
        let raw_format = if bits == 16 { "s16le" } else { "s24le" };
        let args = [
            "-nostdin",
            "-v",
            "error",
            "-xerror",
            "-err_detect",
            "crccheck+explode",
            "-i",
            &output.display().to_string(),
            "-f",
            raw_format,
            &raw.display().to_string(),
        ]
        .map(String::from);
        process::run(
            &tools.verified("ffmpeg").unwrap(),
            &args,
            None,
            &mut cancel,
            Duration::from_secs(20),
            |_| {},
        )
        .await
        .unwrap();
        assert!(
            std::fs::read(&raw).unwrap() == pcm,
            "PCM {bits} bits must match byte for byte"
        );

        let args = [
            "-v",
            "error",
            "-show_entries",
            "stream=bits_per_raw_sample:format_tags=artist,title",
            "-of",
            "json",
            &output.display().to_string(),
        ]
        .map(String::from);
        let metadata = process::run(
            &tools.verified("ffprobe").unwrap(),
            &args,
            None,
            &mut cancel,
            Duration::from_secs(20),
            |_| {},
        )
        .await
        .unwrap();
        let metadata: serde_json::Value = serde_json::from_str(&metadata).unwrap();
        assert_eq!(
            metadata["streams"][0]["bits_per_raw_sample"],
            bits.to_string()
        );
        assert_eq!(metadata["format"]["tags"]["title"], title);
        assert_eq!(metadata["format"]["tags"]["artist"], "Artiste");
        assert!(std::fs::read(&source).unwrap() == wav);
        let duplicate = engine::convert_local(&no_tools, &source, &request, &work, &mut cancel)
            .await
            .unwrap_err();
        assert_eq!(duplicate.code, "FILE_EXISTS");
        assert!(std::fs::read(&output).unwrap() == encoded);

        let cancelled = work.join("cancelled");
        std::fs::create_dir(&cancelled).unwrap();
        sender.send(true).unwrap();
        let error = engine::convert_local(&no_tools, &source, &request, &cancelled, &mut cancel)
            .await
            .unwrap_err();
        assert_eq!(error.code, "DOWNLOAD_CANCELLED");
        assert!(!cancelled.join("converted.flac").exists());
        sender.send(false).unwrap();
        cancel.borrow_and_update();
    }
}

#[tokio::test]
async fn native_service_extracts_original_audio_and_produces_compatible_mp4() {
    let tools = Tools::load(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("binaries"));
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("combined.mkv");
    let (_tx, mut cancel) = tokio::sync::watch::channel(false);
    let args = [
        "-nostdin",
        "-loglevel",
        "error",
        "-f",
        "lavfi",
        "-i",
        "color=size=32x32:duration=0.5",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=440:duration=0.5",
        "-c:v",
        "mpeg4",
        "-c:a",
        "pcm_s16le",
        &source.display().to_string(),
    ]
    .map(String::from);
    process::run(
        &tools.verified("ffmpeg").unwrap(),
        &args,
        None,
        &mut cancel,
        Duration::from_secs(20),
        |_| {},
    )
    .await
    .unwrap();
    let mut request = DownloadRequest {
        url: "https://vimeo.com/1".into(),
        title: "Essai de pistes".into(),
        kind: "audio".into(),
        format: "original".into(),
        quality: 0,
        bitrate: 192,
        destination: root.path().display().to_string(),
        metadata: false,
    };
    assert!(
        engine::validate_output(&tools, &source, &request, &mut cancel)
            .await
            .is_err()
    );
    let audio = engine::convert(&tools, &source, &request, root.path(), &mut cancel)
        .await
        .unwrap();
    assert_eq!(audio.extension().unwrap(), "mka");
    engine::validate_output(&tools, &audio, &request, &mut cancel)
        .await
        .unwrap();
    request.kind = "video".into();
    request.format = "mp4".into();
    assert!(
        engine::validate_output(&tools, &source, &request, &mut cancel)
            .await
            .is_err()
    );
    let video = engine::convert(&tools, &source, &request, root.path(), &mut cancel)
        .await
        .unwrap();
    assert_eq!(video.extension().unwrap(), "mp4");
    engine::validate_output(&tools, &video, &request, &mut cancel)
        .await
        .unwrap();

    use audioforge_lib::{
        domain::{OutputOptions, Settings, Status},
        queue::Queue,
        storage::Storage,
    };
    let database = root.path().join("local.sqlite");
    let queue = Queue::new(
        Storage::open(&database).unwrap(),
        tools,
        Settings {
            destination: request.destination.clone(),
            audio_format: "mp3".into(),
            video_format: "mp4".into(),
            mp3_bitrate: 192,
            concurrency: 1,
            metadata: true,
        },
        |_| {},
    )
    .unwrap();
    let original_size = std::fs::metadata(&video).unwrap().len();
    let queued = queue
        .enqueue_local(
            OutputOptions {
                kind: "audio".into(),
                format: "mp3".into(),
                quality: 0,
                bitrate: 192,
                destination: request.destination,
                metadata: true,
            },
            &video,
        )
        .unwrap();
    queue.start();
    let finished = tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            let task = queue.tasks().unwrap().remove(0);
            if task.status.terminal() {
                break task;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(finished.status, Status::Completed, "{:?}", finished.error);
    assert!(finished.details.duration.is_some());
    assert!(queue.file_sizes(&[queued.id]).unwrap()[&finished.id].unwrap() > 0);
    assert_eq!(std::fs::metadata(&video).unwrap().len(), original_size);
    assert_eq!(
        Storage::open(&database).unwrap().tasks().unwrap()[0].status,
        Status::Completed
    );
}
