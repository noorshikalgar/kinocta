//! What the server knows about a film being watched: the file it has, and the
//! work it does when it makes a smaller copy. In words, for the details panel.

use serde_json::Value;

use crate::mpv::{channels, codec};

/// What it is, and its value.
pub type Facts = Vec<(&'static str, String)>;

pub fn rate(bits: f64) -> String {
    match bits {
        b if b >= 1e6 => format!("{:.1} Mbit/s", b / 1e6),
        b => format!("{:.0} kbit/s", b / 1e3),
    }
}

pub fn frames(a_second: f64) -> String {
    let s = format!("{a_second:.2}");
    format!("{} fps", s.trim_end_matches('0').trim_end_matches('.'))
}

pub fn size(bytes: f64) -> String {
    match bytes {
        b if b >= 1e9 => format!("{:.1} GB", b / 1e9),
        b => format!("{:.0} MB", b / 1e6),
    }
}

pub fn join(l: Vec<Option<String>>) -> String {
    let l: Vec<_> = l.into_iter().flatten().filter(|s| !s.is_empty()).collect();
    l.join(", ")
}

fn text(v: &Value, k: &str) -> Option<String> {
    v[k].as_str().filter(|s| !s.is_empty()).map(str::to_owned)
}

fn number(v: &Value, k: &str) -> Option<f64> {
    v[k].as_f64().filter(|n| *n > 0.)
}

/// The file on the server, from its "media source".
pub fn original(source: &Value) -> Facts {
    let none = vec![];
    let streams = source["MediaStreams"].as_array().unwrap_or(&none);
    let of = |kind: &'static str| streams.iter().filter(move |s| s["Type"] == kind);
    let mut l = vec![
        ("Name", text(source, "Name").unwrap_or_default()),
        (
            "File",
            join(vec![
                text(source, "Container").map(|c| c.to_uppercase()),
                number(source, "Size").map(size),
                number(source, "Bitrate").map(rate),
            ]),
        ),
    ];
    if let Some(v) = of("Video").next() {
        let light = text(v, "VideoRangeType").or_else(|| text(v, "VideoRange"));
        l.push((
            "Picture",
            join(vec![
                number(v, "Width")
                    .zip(number(v, "Height"))
                    .map(|(w, h)| format!("{w} × {h}")),
                light.map(|r| range(&r)),
            ]),
        ));
        l.push((
            "Video",
            join(vec![
                text(v, "Codec").map(|c| codec(&c)),
                text(v, "Profile"),
                number(v, "BitDepth").map(|b| format!("{b} bit")),
                number(v, "RealFrameRate")
                    .or_else(|| number(v, "AverageFrameRate"))
                    .map(frames),
                number(v, "BitRate").map(rate),
            ]),
        ));
    }
    let sounds: Vec<_> = of("Audio")
        .map(|s| {
            join(vec![
                text(s, "Language").map(|l| crate::mpv::language(&l)),
                text(s, "Codec").map(|c| codec(&c)),
                text(s, "Profile").filter(|p| p.contains("Atmos") || p.contains("DTS")),
                number(s, "Channels").map(|c| channels(c as u32)),
                number(s, "SampleRate").map(|r| format!("{} kHz", r / 1e3)),
                number(s, "BitRate").map(rate),
            ])
        })
        .collect();
    l.push(("Sound", sounds.join("\n")));
    let words = of("Subtitle").count();
    if words > 0 {
        let drawn = of("Subtitle")
            .filter(|s| s["IsTextSubtitleStream"] == false)
            .count();
        l.push((
            "Subtitles",
            match drawn {
                0 => format!("{words}"),
                n => format!("{words}, {n} of them pictures"),
            },
        ));
    }
    l.retain(|f| !f.1.is_empty());
    l
}

fn range(r: &str) -> String {
    match r {
        r if r.starts_with("DOVI") => "Dolby Vision".into(),
        "HLG" => "HDR (HLG)".into(),
        "HDR10Plus" => "HDR10+".into(),
        r => r.into(),
    }
}

/// What the server does to make the copy, from its "transcoding info".
/// `file` is the media source the copy is made from.
pub fn work(info: &Value, file: &Value) -> Facts {
    let none = vec![];
    let streams = file["MediaStreams"].as_array().unwrap_or(&none);
    let from = |kind: &str| {
        let s = streams.iter().find(|s| s["Type"] == kind)?;
        text(s, "Codec").map(|c| codec(&c))
    };
    let change = |kind: &str, to: &str, direct: &str| {
        let to = codec(&text(info, to)?);
        Some(match (info[direct] == true, from(kind)) {
            (true, _) => format!("{to}, not changed"),
            // A film has many sounds, and this may be another one.
            (_, Some(from)) if kind == "Video" => format!("{from} to {to}"),
            _ => format!("Made into {to}"),
        })
    };
    // A list, or in some versions one name.
    let why: Vec<_> = match &info["TranscodeReasons"] {
        Value::Array(l) => l.iter().filter_map(Value::as_str).map(reason).collect(),
        Value::String(s) => s.split(',').map(|s| reason(s.trim())).collect(),
        _ => vec![],
    };
    let mut l = vec![
        ("Why", why.join("\n")),
        (
            "Video",
            join(vec![
                change("Video", "VideoCodec", "IsVideoDirect"),
                number(info, "Width")
                    .zip(number(info, "Height"))
                    .map(|(w, h)| format!("{w} × {h}")),
            ]),
        ),
        (
            "Sound",
            join(vec![
                change("Audio", "AudioCodec", "IsAudioDirect"),
                number(info, "AudioChannels").map(|c| channels(c as u32)),
            ]),
        ),
        (
            "Sent as",
            join(vec![
                text(info, "Container").map(|c| c.to_uppercase()),
                number(info, "Bitrate").map(rate),
            ]),
        ),
        (
            "Made by",
            match text(info, "HardwareAccelerationType").as_deref() {
                Some("none") => "The processor".into(),
                Some(h) => format!("Graphics hardware ({h})"),
                None => String::new(),
            },
        ),
        (
            "Speed",
            number(info, "Framerate").map(frames).unwrap_or_default(),
        ),
        (
            "Ready",
            number(info, "CompletionPercentage")
                .map(|p| format!("{:.0} % of the film", p.min(100.)))
                .unwrap_or_default(),
        ),
    ];
    l.retain(|f| !f.1.is_empty());
    l
}

/// "VideoCodecNotSupported" in words.
fn reason(name: &str) -> String {
    match name {
        "ContainerBitrateExceedsLimit" => {
            return "The file needs more than the chosen quality".into()
        }
        "DirectPlayError" => return "Playing the original failed".into(),
        _ => {}
    }
    let mut s = String::new();
    for (i, c) in name.chars().enumerate() {
        match c.is_uppercase() && i > 0 {
            true => s.extend([' ', c.to_ascii_lowercase()]),
            false => s.push(c),
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn file() -> Value {
        json!({"Name": "Film.2024", "Container": "mkv", "Size": 24_300_000_000u64, "Bitrate": 27_400_000, "MediaStreams": [
            {"Type": "Video", "Codec": "hevc", "Profile": "Main 10", "Width": 3840, "Height": 1600, "BitDepth": 10,
             "VideoRangeType": "DOVIWithHDR10", "RealFrameRate": 23.976, "BitRate": 24_000_000},
            {"Type": "Audio", "Codec": "truehd", "Language": "eng", "Channels": 8, "SampleRate": 48000, "Profile": "Dolby TrueHD + Dolby Atmos"},
            {"Type": "Audio", "Codec": "ac3", "Language": "hin", "Channels": 6, "BitRate": 640_000},
            {"Type": "Subtitle", "IsTextSubtitleStream": true}, {"Type": "Subtitle", "IsTextSubtitleStream": false}]})
    }

    fn told(l: &Facts, what: &str) -> String {
        l.iter()
            .find(|f| f.0 == what)
            .map_or("-".into(), |f| f.1.clone())
    }

    #[test]
    fn tells_about_the_file() {
        let l = original(&file());
        assert_eq!(told(&l, "File"), "MKV, 24.3 GB, 27.4 Mbit/s");
        assert_eq!(told(&l, "Picture"), "3840 × 1600, Dolby Vision");
        assert_eq!(
            told(&l, "Video"),
            "H.265, Main 10, 10 bit, 23.98 fps, 24.0 Mbit/s"
        );
        assert_eq!(
            told(&l, "Sound"),
            "English, Dolby TrueHD, Dolby TrueHD + Dolby Atmos, 7.1, 48 kHz\nHindi, Dolby Digital, 5.1, 640 kbit/s"
        );
        assert_eq!(told(&l, "Subtitles"), "2, 1 of them pictures");
        // A server that says nothing breaks nothing.
        assert!(original(&Value::Null).is_empty());
    }

    #[test]
    fn tells_what_the_server_does() {
        let info = json!({"VideoCodec": "h264", "AudioCodec": "aac", "Container": "ts", "IsVideoDirect": false, "IsAudioDirect": true,
            "Bitrate": 4_000_000, "Framerate": 143.0, "CompletionPercentage": 12.4, "Width": 1280, "Height": 532, "AudioChannels": 2,
            "HardwareAccelerationType": "nvenc", "TranscodeReasons": ["ContainerBitrateExceedsLimit", "VideoCodecNotSupported"]});
        let l = work(&info, &file());
        assert_eq!(told(&l, "Video"), "H.265 to H.264, 1280 × 532");
        assert_eq!(told(&l, "Sound"), "AAC, not changed, stereo");
        assert_eq!(told(&l, "Made by"), "Graphics hardware (nvenc)");
        assert_eq!(told(&l, "Speed"), "143 fps");
        assert_eq!(told(&l, "Ready"), "12 % of the film");
        assert_eq!(
            told(&l, "Why"),
            "The file needs more than the chosen quality\nVideo codec not supported"
        );
        assert!(work(&Value::Null, &Value::Null).is_empty());
    }
}
