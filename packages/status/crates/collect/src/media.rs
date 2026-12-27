//! What's really in a video file, as mediainfo reads it: a release's name only
//! says so much, and nothing of how much detail there's room for.

use std::{process::Stdio, time::Duration};

use serde::Deserialize;
use tokio::{process::Command, time::timeout};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Media {
    /// "HEVC", "AVC"
    pub codec: String,
    pub width: i64,
    pub height: i64,
    /// Bits a second, of the video alone
    pub bitrate: Option<i64>,
    /// "Dolby Vision (profile 8)", "HDR10+"; empty for SDR
    pub hdr: Vec<String>,
    pub audio: Vec<Audio>,
    /// "en", "sv", each once; not those only for foreign parts ("forced")
    pub subtitles: Vec<String>,
    /// There are some that don't say their language
    pub unmarked_subtitles: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Audio {
    /// "Dolby Digital Plus with Dolby Atmos", or just "AAC"
    pub format: String,
    pub channels: Option<i64>,
    pub bitrate: Option<i64>,
    pub language: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Output {
    media: Option<Tracks>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Tracks {
    track: Vec<Track>,
}

/// Every value is text, numbers too.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Track {
    #[serde(rename = "@type")]
    kind: String,
    format: Option<String>,
    #[serde(rename = "Format_Commercial_IfAny")]
    commercial: Option<String>,
    bit_rate: Option<String>,
    width: Option<String>,
    height: Option<String>,
    channels: Option<String>,
    language: Option<String>,
    forced: Option<String>,
    #[serde(rename = "HDR_Format")]
    hdr: Option<String>,
    #[serde(rename = "HDR_Format_Profile")]
    hdr_profile: Option<String>,
    #[serde(rename = "HDR_Format_Compatibility")]
    hdr_compatibility: Option<String>,
    #[serde(rename = "transfer_characteristics")]
    transfer: Option<String>,
}

/// None if it can't be told: no mediainfo, or nothing it can read.
pub async fn read(path: &str) -> Option<Media> {
    // Never an option, nor an address, which mediainfo would fetch
    if !path.starts_with('/') {
        return None;
    }
    let mut command = Command::new("mediainfo");
    command
        .args(["--Output=JSON", path])
        .stdin(Stdio::null())
        .kill_on_drop(true);
    let output = timeout(Duration::from_secs(20), command.output()).await;
    match output {
        Ok(Ok(output)) => parse(&output.stdout),
        Ok(Err(error)) => {
            eprintln!("status: mediainfo: {error}");
            None
        }
        Err(_) => {
            eprintln!("status: mediainfo took too long");
            None
        }
    }
}

fn parse(json: &[u8]) -> Option<Media> {
    let tracks = serde_json::from_slice::<Output>(json).ok()?.media?.track;
    let of = |kind: &'static str| tracks.iter().filter(move |t| t.kind == kind);
    let video = of("Video").next()?;
    let text = || of("Text").filter(|t| t.forced.as_deref() != Some("Yes"));
    let mut subtitles: Vec<_> = text().filter_map(language).collect();
    subtitles.sort();
    subtitles.dedup();
    let audio = of("Audio").map(|track| Audio {
        format: track.commercial.clone().or(track.format.clone()).unwrap_or_default(),
        channels: number(&track.channels),
        bitrate: number(&track.bit_rate),
        language: language(track),
    });
    Some(Media {
        codec: video.format.clone().unwrap_or_default(),
        width: number(&video.width).unwrap_or_default(),
        height: number(&video.height).unwrap_or_default(),
        bitrate: number(&video.bit_rate),
        hdr: hdr(video),
        audio: audio.collect(),
        subtitles,
        unmarked_subtitles: text().any(|t| language(t).is_none()),
    })
}

fn number(text: &Option<String>) -> Option<i64> {
    let number: f64 = text.as_ref()?.parse().ok()?;
    (number > 0.0).then_some(number as i64)
}

/// Without the country: "en" of "en-US".
fn language(track: &Track) -> Option<String> {
    let language = track.language.as_ref()?.split('-').next()?;
    match language.to_lowercase().as_str() {
        "" | "und" => None,
        // Norwegian either way
        "nb" | "nn" => Some("no".to_owned()),
        language => Some(language.to_owned()),
    }
}

/// How files mark a language that Sonarr and Radarr call this.
pub fn language_code(name: &str) -> Option<&'static str> {
    // Without the country, as in "Portuguese (Brazil)"
    Some(match name.split(" (").next()? {
        "Arabic" => "ar",
        "Bulgarian" => "bg",
        "Chinese" => "zh",
        "Croatian" => "hr",
        "Czech" => "cs",
        "Danish" => "da",
        "Dutch" | "Flemish" => "nl",
        "English" => "en",
        "Estonian" => "et",
        "Finnish" => "fi",
        "French" => "fr",
        "German" => "de",
        "Greek" => "el",
        "Hebrew" => "he",
        "Hindi" => "hi",
        "Hungarian" => "hu",
        "Icelandic" => "is",
        "Indonesian" => "id",
        "Irish" => "ga",
        "Italian" => "it",
        "Japanese" => "ja",
        "Korean" => "ko",
        "Latvian" => "lv",
        "Lithuanian" => "lt",
        "Norwegian" => "no",
        "Persian" => "fa",
        "Polish" => "pl",
        "Portuguese" => "pt",
        "Romanian" => "ro",
        "Russian" => "ru",
        "Serbian" => "sr",
        "Slovak" => "sk",
        "Slovenian" => "sl",
        "Spanish" => "es",
        "Swedish" => "sv",
        "Tamil" => "ta",
        "Thai" => "th",
        "Turkish" => "tr",
        "Ukrainian" => "uk",
        "Vietnamese" => "vi",
        _ => return None,
    })
}

fn hdr(video: &Track) -> Vec<String> {
    let of = |text: &Option<String>| text.clone().unwrap_or_default();
    let (format, compatible, transfer) = (of(&video.hdr), of(&video.hdr_compatibility), of(&video.transfer));
    let mut kinds = Vec::new();
    if format.contains("Dolby Vision") {
        // Which decides where it plays: 8 has another to fall back to, 5
        // hasn't, and 7 is as on discs. "dvhe.08 / ", in the formats' order
        let at = format.split(" / ").position(|f| f.contains("Dolby Vision"));
        let profile = of(&video.hdr_profile);
        let profile = at.and_then(|at| {
            profile
                .split(" / ")
                .nth(at)?
                .split('.')
                .nth(1)?
                .trim()
                .parse::<u8>()
                .ok()
        });
        kinds.push(match profile {
            Some(profile) => format!("Dolby Vision (profile {profile})"),
            None => "Dolby Vision".to_owned(),
        });
    }
    if compatible.contains("HDR10+") || format.contains("2094 App 4") {
        kinds.push("HDR10+".to_owned());
    } else if compatible.contains("HDR10") || format.contains("2086") || format.is_empty() && transfer.contains("PQ") {
        kinds.push("HDR10".to_owned());
    } else if transfer.contains("HLG") {
        kinds.push("HLG".to_owned());
    }
    kinds
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn video(more: serde_json::Value) -> Option<Media> {
        let mut video = json!({ "@type": "Video", "Format": "HEVC", "Width": "3840", "Height": "1744" });
        video.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        let tracks = json!([
            { "@type": "General", "Format": "Matroska", "OverallBitRate": "15805784" },
            video,
            {
                "@type": "Audio", "Format": "E-AC-3", "Channels": "6", "BitRate": "768000", "Language": "en-US",
                "Format_Commercial_IfAny": "Dolby Digital Plus with Dolby Atmos"
            },
            { "@type": "Text", "Language": "sv-SE" },
            { "@type": "Text", "Language": "en" },
            { "@type": "Text", "Language": "en", "Title": "SDH" },
            { "@type": "Text", "Language": "fr", "Forced": "Yes" },
            { "@type": "Text" }
        ]);
        parse(json!({ "media": { "track": tracks } }).to_string().as_bytes())
    }

    #[test]
    fn a_file() {
        let media = video(json!({
            "BitRate": "15030876", "HDR_Format": "Dolby Vision / SMPTE ST 2094 App 4",
            "HDR_Format_Profile": "dvhe.08 / ",
            "HDR_Format_Compatibility": "HDR10 / HDR10+ Profile B", "transfer_characteristics": "PQ"
        }))
        .unwrap();
        assert_eq!((media.codec.as_str(), media.width, media.height), ("HEVC", 3840, 1744));
        assert_eq!(media.bitrate, Some(15_030_876));
        assert_eq!(media.hdr, ["Dolby Vision (profile 8)", "HDR10+"]);
        assert_eq!(media.subtitles, ["en", "sv"]);
        assert!(media.unmarked_subtitles);
        let audio = Audio {
            format: "Dolby Digital Plus with Dolby Atmos".into(),
            channels: Some(6),
            bitrate: Some(768_000),
            language: Some("en".into()),
        };
        assert_eq!(media.audio, [audio]);
    }

    #[test]
    fn kinds_of_hdr() {
        let hdr = |more| video(more).unwrap().hdr;
        assert_eq!(hdr(json!({})), [] as [&str; 0]);
        assert_eq!(hdr(json!({ "transfer_characteristics": "BT.709" })), [] as [&str; 0]);
        assert_eq!(hdr(json!({ "transfer_characteristics": "PQ" })), ["HDR10"]);
        assert_eq!(hdr(json!({ "transfer_characteristics": "HLG" })), ["HLG"]);
        let both = json!({ "HDR_Format": "Dolby Vision / SMPTE ST 2086", "HDR_Format_Compatibility": "HDR10 / HDR10" });
        assert_eq!(hdr(both), ["Dolby Vision", "HDR10"]);
        // Profile 5 has no other to fall back to
        let alone =
            json!({ "HDR_Format": "Dolby Vision", "HDR_Format_Profile": "dvhe.05", "transfer_characteristics": "PQ" });
        assert_eq!(hdr(alone), ["Dolby Vision (profile 5)"]);
    }

    #[test]
    fn not_a_video() {
        assert_eq!(parse(b""), None);
        assert_eq!(parse(br#"{"media":null}"#), None);
        assert_eq!(parse(br#"{"media":{"track":[{"@type":"General"}]}}"#), None);
    }
}
