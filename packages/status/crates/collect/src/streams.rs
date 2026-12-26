//! What Jellyfin is playing, and what it has to do to play it.

use jiff::SignedDuration;

use crate::raw::{
    Raw,
    jellyfin::{Item, MediaStream, Session, Transcoding},
};

#[derive(Debug, Clone, PartialEq)]
pub struct Stream {
    pub id: String,
    pub user: String,
    /// "Living room · Jellyfin Android TV"
    pub device: String,
    pub title: String,
    pub subtitle: String,
    pub paused: bool,
    pub position: SignedDuration,
    pub length: Option<SignedDuration>,
    pub method: Method,
    pub video: Option<Change>,
    pub audio: Option<Change>,
    pub tonemap: Tonemap,
    /// Why it isn't played as it is
    pub reasons: Vec<String>,
    /// "VAAPI"; none in software
    pub hardware: Option<String>,
    /// Bits a second, of what's sent
    pub bitrate: Option<i64>,
    /// How fast it's being transcoded
    pub framerate: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    /// The file as it is
    Direct,
    /// Video and audio as they are, in another container
    Remux,
    /// Only the audio is converted
    AudioTranscode,
    Transcode,
}

/// What the file has, and what's sent if that's something else.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub from: String,
    pub to: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tonemap {
    /// The file isn't HDR
    NotHdr,
    /// HDR, sent as it is
    Kept,
    /// HDR turned into SDR: ffmpeg's command says so
    Yes,
    /// HDR that's transcoded, but the command wasn't found
    Likely,
}

pub fn streams(raw: &Raw) -> Vec<Stream> {
    let sessions = raw.sessions.data.iter();
    let mut streams: Vec<_> = sessions
        .filter_map(|s| {
            Some(stream(
                s,
                s.now_playing_item.as_ref()?,
                raw.tonemaps.get(&s.id).copied().flatten(),
            ))
        })
        .collect();
    streams.sort_by(|a, b| (&a.user, &a.id).cmp(&(&b.user, &b.id)));
    streams
}

/// A session whose video is HDR and is being transcoded: worth looking up
/// whether it's tone mapped.
pub fn may_tonemap(session: &Session) -> bool {
    let video = session.now_playing_item.as_ref().and_then(|i| track(i, "Video", None));
    video.is_some_and(is_hdr) && transcoding(session).is_some_and(|t| !t.is_video_direct)
}

/// Whether ffmpeg was told to tone map, from the log of a transcode: the
/// file's details as JSON, then the command.
pub fn tonemaps(log: &str) -> Option<bool> {
    let mut lines = log.lines().filter(|l| !l.starts_with('{'));
    let command = lines.find(|l| l.contains("ffmpeg") && l.contains(" -i "))?;
    // Only its filters: a file name could say anything
    let filters = [" -vf ", " -filter_complex ", " -filter:v "];
    let filters = filters.iter().filter_map(|option| {
        let value = command.split_once(option)?.1.trim_start();
        Some(match value.strip_prefix('"') {
            Some(quoted) => quoted.split('"').next().unwrap_or_default(),
            None => value.split(' ').next().unwrap_or_default(),
        })
    });
    // tonemap_opencl, tonemap_vaapi, vpp_qsv's tonemap=1, libplacebo's
    // tonemapping, …
    Some(
        filters
            .into_iter()
            .any(|f| f.contains("tonemap") && !f.contains("tonemap=0")),
    )
}

/// Only when Jellyfin uses it: what it says of an earlier one can linger.
fn transcoding(session: &Session) -> Option<&Transcoding> {
    let direct = session.play_state.play_method.as_deref() == Some("DirectPlay");
    session.transcoding_info.as_ref().filter(|_| !direct)
}

fn track<'a>(item: &'a Item, kind: &str, index: Option<i64>) -> Option<&'a MediaStream> {
    let mut tracks = item.media_streams.iter().filter(|s| s.kind == kind);
    match index {
        Some(index) => tracks.clone().find(|s| s.index == index).or_else(|| tracks.next()),
        None => tracks.next(),
    }
}

fn is_hdr(video: &MediaStream) -> bool {
    let kind = video.video_range_type.as_deref().unwrap_or_default();
    // Dolby Vision with an SDR base plays as SDR anywhere
    video.video_range.as_deref() == Some("HDR") && kind != "DOVIWithSDR"
}

fn stream(session: &Session, item: &Item, tonemapped: Option<bool>) -> Stream {
    let state = &session.play_state;
    let transcoding = transcoding(session);
    let method = match transcoding {
        None if state.play_method.as_deref() == Some("DirectStream") => Method::Remux,
        None => Method::Direct,
        Some(t) => match (t.is_video_direct, t.is_audio_direct) {
            (true, true) => Method::Remux,
            (true, false) => Method::AudioTranscode,
            _ => Method::Transcode,
        },
    };
    let video = track(item, "Video", None);
    let audio = track(item, "Audio", state.audio_stream_index);
    let (title, subtitle) = names(item);
    let ticks = |t: i64| SignedDuration::from_millis(t / 10_000);
    Stream {
        id: session.id.clone(),
        user: session.user_name.clone().unwrap_or_else(|| "Someone".to_owned()),
        device: [&session.device_name, &session.client]
            .into_iter()
            .flatten()
            .filter(|n| !n.is_empty())
            .cloned()
            .collect::<Vec<_>>()
            .join(" · "),
        title,
        subtitle,
        paused: state.is_paused,
        position: ticks(state.position_ticks.unwrap_or_default()),
        length: item.run_time_ticks.filter(|t| *t > 0).map(ticks),
        method,
        video: video.map(|v| Change {
            from: video_name(v.codec.as_deref(), v.width, v.height),
            to: transcoding
                .filter(|t| !t.is_video_direct)
                .map(|t| video_name(t.video_codec.as_deref(), t.width, t.height)),
        }),
        audio: audio.map(|a| Change {
            from: audio_name(a.codec.as_deref(), a.channels),
            to: transcoding
                .filter(|t| !t.is_audio_direct)
                .map(|t| audio_name(t.audio_codec.as_deref(), t.audio_channels)),
        }),
        tonemap: match video {
            Some(video) if is_hdr(video) => match (method, tonemapped) {
                (Method::Transcode, Some(true)) => Tonemap::Yes,
                (Method::Transcode, None) => Tonemap::Likely,
                _ => Tonemap::Kept,
            },
            _ => Tonemap::NotHdr,
        },
        reasons: transcoding
            .map(|t| {
                t.transcode_reasons
                    .iter()
                    .filter(|r| !r.is_empty())
                    .map(|r| reason(r))
                    .collect()
            })
            .unwrap_or_default(),
        hardware: transcoding
            .filter(|t| !t.is_video_direct)
            .and_then(|t| t.hardware_acceleration_type.as_deref())
            .filter(|h| !h.is_empty() && !h.eq_ignore_ascii_case("none"))
            .map(str::to_uppercase),
        bitrate: transcoding
            .and_then(|t| t.bitrate)
            .or_else(|| {
                let tracks = [video, audio].into_iter().flatten();
                tracks.map(|t| t.bit_rate).sum::<Option<i64>>()
            })
            .filter(|b| *b > 0),
        framerate: transcoding
            .filter(|t| !t.is_video_direct)
            .and_then(|t| t.framerate)
            .filter(|f| *f > 0.0),
    }
}

fn names(item: &Item) -> (String, String) {
    match (&item.series_name, item.kind.as_str()) {
        (Some(series), _) => {
            let number = match (item.parent_index_number, item.index_number) {
                (Some(season), Some(episode)) => format!("S{season:02}E{episode:02} · "),
                _ => String::new(),
            };
            (series.clone(), format!("{number}{}", item.name))
        }
        (_, "Audio") => (item.name.clone(), item.album_artist.clone().unwrap_or_default()),
        _ => (
            item.name.clone(),
            item.production_year.map(|y| y.to_string()).unwrap_or_default(),
        ),
    }
}

/// "HEVC 4K", "H264 1080p"
fn video_name(codec: Option<&str>, width: Option<i64>, height: Option<i64>) -> String {
    let codec = codec.unwrap_or("video").to_uppercase();
    // By width too: a wide film has fewer lines
    let size = match (width.unwrap_or_default(), height.unwrap_or_default()) {
        (0, 0) => return codec,
        (w, h) if w > 2600 || h > 1500 => "4K",
        (w, h) if w > 1920 || h > 1100 => "1440p",
        (w, h) if w > 1300 || h > 750 => "1080p",
        (w, h) if w > 1050 || h > 580 => "720p",
        (_, h) if h > 480 => "576p",
        _ => "480p",
    };
    format!("{codec} {size}")
}

/// "TRUEHD 7.1"
fn audio_name(codec: Option<&str>, channels: Option<i64>) -> String {
    let codec = codec.unwrap_or("audio").to_uppercase();
    match channels {
        Some(1) => format!("{codec} mono"),
        Some(2) => format!("{codec} stereo"),
        Some(6) => format!("{codec} 5.1"),
        Some(8) => format!("{codec} 7.1"),
        Some(n) if n > 0 => format!("{codec} {n} channels"),
        _ => codec,
    }
}

/// Jellyfin's TranscodeReason, in words.
fn reason(reason: &str) -> String {
    let text = match reason {
        "ContainerNotSupported" => "The device can't play this container",
        "VideoCodecNotSupported" => "The device can't play this video codec",
        "AudioCodecNotSupported" => "The device can't play this audio codec",
        "SubtitleCodecNotSupported" => "The subtitles have to be burned in",
        "VideoRangeTypeNotSupported" => "The device can't show this kind of HDR",
        "VideoProfileNotSupported" | "VideoLevelNotSupported" => "The device can't play this video profile",
        "VideoResolutionNotSupported" => "The resolution is too high for the device",
        "VideoBitDepthNotSupported" => "The device can't play this colour depth",
        "VideoFramerateNotSupported" => "The frame rate is too high for the device",
        "AudioChannelsNotSupported" => "Too many audio channels for the device",
        "ContainerBitrateExceedsLimit" | "VideoBitrateNotSupported" | "AudioBitrateNotSupported" => {
            "The bitrate is over the device's or the user's limit"
        }
        "DirectPlayError" => "Playing it as it is failed",
        other => return words(other),
    };
    text.to_owned()
}

/// "RefFramesNotSupported" → "Ref frames not supported"
fn words(name: &str) -> String {
    let mut text = String::with_capacity(name.len() + 8);
    for (i, c) in name.char_indices() {
        if i > 0 && c.is_ascii_uppercase() {
            text.push(' ');
            text.push(c.to_ascii_lowercase());
        } else {
            text.push(c);
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    fn session(method: &str, range: &str, transcoding: Value) -> Raw {
        let mut raw = Raw::default();
        raw.sessions.data = serde_json::from_value(json!([
            { "Id": "idle", "UserName": "nobody" },
            {
                "Id": "s1", "UserName": "ada", "DeviceName": "TV", "Client": "Jellyfin Android TV",
                "NowPlayingItem": {
                    "Name": "Pilot", "Type": "Episode", "SeriesName": "A Show", "ParentIndexNumber": 1, "IndexNumber": 2,
                    "RunTimeTicks": 36_000_000_000i64,
                    "MediaStreams": [
                        { "Type": "Video", "Index": 0, "Codec": "hevc", "Width": 3840, "Height": 1600, "BitRate": 50_000_000, "VideoRange": range, "VideoRangeType": "HDR10" },
                        { "Type": "Audio", "Index": 1, "Codec": "truehd", "Channels": 8, "BitRate": 4_000_000 },
                        { "Type": "Audio", "Index": 2, "Codec": "ac3", "Channels": 6, "BitRate": 640_000 },
                    ]
                },
                "PlayState": { "PlayMethod": method, "PositionTicks": 18_000_000_000i64, "AudioStreamIndex": 2, "MediaSourceId": "abc" },
                "TranscodingInfo": transcoding
            }
        ]))
        .unwrap();
        raw
    }

    fn transcode() -> Value {
        json!({
            "VideoCodec": "h264", "AudioCodec": "aac", "Width": 1920, "Height": 800, "AudioChannels": 2, "Bitrate": 8_000_000,
            "HardwareAccelerationType": "vaapi", "TranscodeReasons": ["VideoRangeTypeNotSupported"]
        })
    }

    #[test]
    fn direct_play() {
        // What's left of an earlier transcode doesn't count
        let raw = session("DirectPlay", "HDR", transcode());
        let streams = streams(&raw);
        assert_eq!(streams.len(), 1);
        let stream = &streams[0];
        assert_eq!(
            (stream.title.as_str(), stream.subtitle.as_str()),
            ("A Show", "S01E02 · Pilot")
        );
        assert_eq!(stream.method, Method::Direct);
        assert_eq!(stream.tonemap, Tonemap::Kept);
        assert_eq!(
            stream.video,
            Some(Change {
                from: "HEVC 4K".into(),
                to: None
            })
        );
        // The track that's chosen, not the first
        assert_eq!(
            stream.audio,
            Some(Change {
                from: "AC3 5.1".into(),
                to: None
            })
        );
        assert_eq!(stream.bitrate, Some(50_640_000));
        assert_eq!(stream.position, SignedDuration::from_mins(30));
    }

    #[test]
    fn transcode_and_tonemap() {
        let mut raw = session("Transcode", "HDR", transcode());
        assert!(may_tonemap(&raw.sessions.data[1]));
        let stream = &streams(&raw)[0];
        assert_eq!(stream.method, Method::Transcode);
        assert_eq!(stream.video.as_ref().unwrap().to.as_deref(), Some("H264 1080p"));
        assert_eq!(stream.hardware.as_deref(), Some("VAAPI"));
        assert_eq!(stream.reasons, ["The device can't show this kind of HDR"]);
        assert_eq!(stream.tonemap, Tonemap::Likely);

        raw.tonemaps.insert("s1".into(), Some(true));
        assert_eq!(streams(&raw)[0].tonemap, Tonemap::Yes);
        raw.tonemaps.insert("s1".into(), Some(false));
        assert_eq!(streams(&raw)[0].tonemap, Tonemap::Kept);
    }

    #[test]
    fn sdr_is_never_tone_mapped() {
        let raw = session("Transcode", "SDR", transcode());
        assert!(!may_tonemap(&raw.sessions.data[1]));
        assert_eq!(streams(&raw)[0].tonemap, Tonemap::NotHdr);
    }

    #[test]
    fn only_the_audio() {
        let raw = session(
            "Transcode",
            "HDR",
            json!({ "IsVideoDirect": true, "AudioCodec": "aac", "HardwareAccelerationType": "vaapi" }),
        );
        let stream = &streams(&raw)[0];
        assert_eq!(stream.method, Method::AudioTranscode);
        assert_eq!(stream.tonemap, Tonemap::Kept);
        assert_eq!(stream.hardware, None);
        assert!(!may_tonemap(&raw.sessions.data[1]));
    }

    #[test]
    fn reasons_as_text_or_a_number() {
        let reasons = |value: Value| {
            streams(&session("Transcode", "SDR", json!({ "TranscodeReasons": value })))[0]
                .reasons
                .len()
        };
        assert_eq!(reasons(json!("VideoCodecNotSupported, RefFramesNotSupported")), 2);
        assert_eq!(reasons(json!(0)), 0);
        assert_eq!(words("RefFramesNotSupported"), "Ref frames not supported");
    }

    #[test]
    fn tonemap_from_the_log() {
        let log = |filter: &str| {
            format!(
                "{{\"Path\":\"/media/tonemap ffmpeg -i .mkv\"}}\n\n/nix/store/x/bin/ffmpeg -analyzeduration 200M -i file:\"/media/tonemap.mkv\" -codec:v:0 hevc_vaapi {filter} -y out.m3u8\n\nffmpeg version 7\n"
            )
        };
        assert_eq!(
            tonemaps(&log("-vf \"setparams=x,tonemap_opencl=format=nv12:p=bt709,hwmap\"")),
            Some(true)
        );
        assert_eq!(
            tonemaps(&log("-filter_complex \"[0:0]vpp_qsv=tonemap=1:format=nv12[main]\"")),
            Some(true)
        );
        assert_eq!(tonemaps(&log("-vf \"scale_vaapi=w=1920\"")), Some(false));
        // Only the file is called that
        assert_eq!(tonemaps(&log("")), Some(false));
        assert_eq!(tonemaps("no command yet"), None);
    }
}
