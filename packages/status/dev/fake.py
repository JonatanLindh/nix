"""Every service the status pages ask, faked on one port, with something in
every state. For working on the pages: see ../README.md.

    python3 fake.py [port]

Anyone can log in as "admin" (password "admin"), an administrator, or as
"kid" (password "kid"), who isn't one.
"""

import datetime
import json
import struct
import sys
import zlib
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, urlparse

START = datetime.datetime.now(datetime.UTC)


def at(**ago):
    return (START - datetime.timedelta(**ago)).strftime("%Y-%m-%dT%H:%M:%SZ")


def elapsed():
    return (datetime.datetime.now(datetime.UTC) - START).total_seconds()


def poster(seed):
    """A 60x90 PNG in a colour of its own."""
    r, g, b = (60 + seed * 53 % 130, 50 + seed * 97 % 120, 70 + seed * 31 % 140)
    rows = b"".join(
        b"\0" + bytes(c * (130 - y) // 130 for _ in range(60) for c in (r, g, b))
        for y in range(90)
    )

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    header = struct.pack(">IIBBBBB", 60, 90, 8, 2, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(rows))
        + chunk(b"IEND", b"")
    )


GB = 1_000_000_000
MOVIES = [
    # id, title, year, more
    (1, "The Glass Harbour", 2025, {}),
    (2, "Paper Satellites", 2024, {"hasFile": True}),
    (3, "Northbound", 2026, {"isAvailable": False, "digitalRelease": at(days=-41)}),
    (4, "A Quiet Orchard", 1987, {}),
    (5, "Salt and Static", 2026, {}),
    (6, "The Long Weekend After the End of Everything", 2023, {}),
    (7, "Lanterns", 2025, {"hasFile": True}),
    (8, "Velvet Comet", 2026, {"isAvailable": False, "inCinemas": at(days=8), "digitalRelease": None}),
]
SERIES = [
    # id, title, seasons as (number, here, out, total)
    (1, "Tidewater", [(1, 8, 8, 8), (2, 3, 8, 8)]),
    (2, "Kitchen Table Physics", [(1, 10, 10, 10), (2, 4, 4, 10)]),
    (3, "The Understudies", [(1, 0, 6, 6)]),
    (4, "Harrow Lane", [(1, 5, 6, 6)]),
    (5, "Saltmarsh", [(1, 0, 0, 8)]),
    (6, "The Ninth Ferry", [(2, 2, 10, 10), (1, 10, 10, 10)]),
]


def movies():
    return [
        {
            "id": i,
            "title": title,
            "year": year,
            "tmdbId": 100 + i,
            "monitored": True,
            "isAvailable": True,
            "added": at(days=9),
            "digitalRelease": at(days=60),
        }
        | more
        for i, title, year, more in MOVIES
    ]


def series():
    return [
        {
            "id": i,
            "title": title,
            "tvdbId": 200 + i,
            "tmdbId": 300 + i,
            "monitored": True,
            "added": at(days=30),
            "seasons": [
                {
                    "seasonNumber": n,
                    "monitored": True,
                    "statistics": {
                        "episodeFileCount": here,
                        "episodeCount": out,
                        "totalEpisodeCount": total,
                        "previousAiring": at(days=12),
                    }
                    | ({"nextAiring": at(days=-3)} if total > out else {}),
                }
                for n, here, out, total in seasons
            ],
        }
        for i, title, seasons in SERIES
    ]


def missing_tv():
    """Searched for, with only the first episodes found (see the queue)."""
    return {
        "records": [
            {"seriesId": 3, "seasonNumber": 1, "episodeNumber": n, "airDateUtc": at(days=12), "lastSearchTime": at(hours=2)}
            for n in range(1, 7)
        ]
        + [
            {"seriesId": 6, "seasonNumber": 2, "episodeNumber": n, "airDateUtc": at(days=900), "lastSearchTime": at(hours=2)}
            for n in (1, 2, 3, 5, 6, 8, 9, 10)
        ]
    }


def missing_movies():
    return {"records": [m for m in movies() if not m.get("hasFile")]}


def queued(i, release, size, done, **more):
    return {
        "id": i,
        "title": release,
        "size": size * GB,
        "sizeleft": size * GB * (1 - done),
        "status": "downloading",
        "trackedDownloadStatus": "ok",
        "trackedDownloadState": "downloading",
        "downloadId": f"HASH{i}",
        "downloadClient": "qBittorrent",
        "indexer": "Example Tracker",
        "quality": {"quality": {"name": "WEBDL-1080p"}},
    } | more


def moving(start, per_second=0.0008):
    return min(1, start + elapsed() * per_second)


def sonarr_queue():
    pack = [
        queued(20 + n, "Tidewater.S02E04-E08.1080p.WEB.H264-GROUP", 14, moving(0.62), downloadId="HASH20", seriesId=1, seasonNumber=2)
        | {"episode": {"seasonNumber": 2, "episodeNumber": n}}
        for n in range(4, 9)
    ]
    singles = [
        queued(30 + n, f"The.Understudies.S01E0{n}.2160p.WEB.H265-GROUP", 6, 0, seriesId=3, seasonNumber=1)
        | {"episode": {"seasonNumber": 1, "episodeNumber": n}}
        for n in range(1, 4)
    ]
    blocked = queued(
        40,
        "Harrow.Lane.S01E06.1080p.WEB.H264-GROUP",
        2,
        1,
        seriesId=4,
        seasonNumber=1,
        status="completed",
        trackedDownloadState="importBlocked",
        trackedDownloadStatus="warning",
        statusMessages=[{"title": "x", "messages": ["Found matching series via grab history, but release was matched to series by ID"]}],
        episode={"seasonNumber": 1, "episodeNumber": 6},
    )
    return {"records": [*pack, *singles, blocked]}


def radarr_queue():
    return {
        "records": [
            queued(1, "The.Glass.Harbour.2025.2160p.UHD.BluRay.REMUX.HDR.HEVC.TrueHD.7.1-GROUP", 62, moving(0.34), movieId=1),
            queued(4, "A.Quiet.Orchard.1987.1080p.BluRay.x264-GROUP", 11, 0.08, movieId=4),
            queued(5, "Salt.and.Static.2026.1080p.WEB.H264-GROUP", 8, 1, movieId=5, status="completed", trackedDownloadState="importing"),
        ]
    }


def torrent(i, size, done, state="downloading", speed=0, eta=8640000, seeds=0, known=0, quiet=0):
    now = int(datetime.datetime.now(datetime.UTC).timestamp())
    return {
        "hash": f"hash{i}",
        "state": state,
        "size": size * GB,
        "progress": done,
        "dlspeed": speed,
        "eta": eta,
        "num_seeds": seeds,
        "num_complete": known,
        "added_on": now - quiet - 600,
        "last_activity": now - quiet,
    }


def torrents():
    return [
        torrent(1, 62, moving(0.34), speed=23_400_000, eta=1740, seeds=14, known=61),
        torrent(4, 11, 0.08, state="stalledDL", seeds=0, known=1, quiet=9 * 3600),
        torrent(5, 8, 1, state="stalledUP"),
        torrent(20, 14, moving(0.62), speed=8_100_000, eta=660, seeds=22, known=140),
        torrent(31, 6, moving(0.41), speed=3_200_000, eta=1100, seeds=5, known=9),
        torrent(32, 6, moving(0.12), speed=1_100_000, eta=4800, seeds=2, known=4),
        torrent(33, 6, 0, state="queuedDL"),
    ]


def request(i, kind, tmdb, who, ago, status=2, media=3, seasons=(), tvdb=None):
    return {
        "id": i,
        "type": kind,
        "status": status,
        "is4k": False,
        "createdAt": ago,
        "updatedAt": ago,
        "seasons": [{"seasonNumber": n} for n in seasons],
        "media": {"tmdbId": tmdb, "tvdbId": tvdb, "status": media, "status4k": 1},
        "requestedBy": {"displayName": who},
    }


def requests():
    return {
        "results": [
            request(1, "movie", 101, "Ada", at(hours=3)),
            request(2, "movie", 199, "Ture", at(minutes=12), status=1, media=2),
            request(3, "tv", 301, "Mum", at(hours=20), seasons=[2], tvdb=201),
            request(4, "movie", 103, "Ada", at(days=6)),
            request(5, "movie", 104, "grandpa@example.com", at(days=2)),
            request(6, "movie", 105, "Ture", at(hours=1)),
            request(7, "movie", 106, "Mum", at(days=4)),
            request(8, "tv", 303, "Ture", at(hours=2), seasons=[1], tvdb=203),
            request(9, "movie", 102, "Ada", at(days=1), status=5, media=5),
            request(10, "tv", 302, "Mum", at(days=3), seasons=[1, 2], tvdb=202),
            request(11, "tv", 304, "Grandpa", at(days=5), seasons=[1], tvdb=204),
            request(12, "movie", 198, "Ture", at(minutes=40)),
            request(14, "movie", 108, "Mum", at(days=1)),
            request(15, "tv", 305, "Ada", at(days=2), seasons=[1], tvdb=205),
            request(16, "tv", 306, "Ada", at(hours=2), seasons=[1, 2], tvdb=206),
            request(13, "movie", 197, "Ture", at(days=2), status=3, media=1),
        ]
    }


DETAILS = {100 + i: (title, year) for i, title, year, _ in MOVIES}
DETAILS |= {300 + i: (title, 2022) for i, title, _ in SERIES}
DETAILS |= {199: ("Moonmilk", 2025), 198: ("Ordinary Thunder", 2024), 197: ("Knife Party 4", 2019)}


def imports_tv():
    return [
        {"date": at(hours=5), "seriesId": 1, "episode": {"seasonNumber": 2, "episodeNumber": n}} for n in (1, 2, 3)
    ] + [{"date": at(days=2), "seriesId": 2, "episode": {"seasonNumber": 2, "episodeNumber": 4}}]


def imports_movies():
    return [{"date": at(hours=22), "movieId": 2}, {"date": at(days=4), "movieId": 7}]


def session(i, user, device, client, item, video, audio, method, position, transcoding=None, paused=False):
    return {
        "Id": f"s{i}",
        "UserName": user,
        "DeviceName": device,
        "Client": client,
        "NowPlayingItem": {"RunTimeTicks": 66_000_000_000, "MediaStreams": [video, audio]} | item,
        "PlayState": {
            "PlayMethod": method,
            "PositionTicks": int((position + (0 if paused else elapsed())) * 10_000_000),
            "MediaSourceId": f"source{i}",
            "AudioStreamIndex": 1,
            "IsPaused": paused,
        },
        "TranscodingInfo": transcoding,
    }


def sessions():
    uhd = {"Type": "Video", "Index": 0, "Codec": "hevc", "Width": 3840, "Height": 1608, "BitRate": 58_000_000, "VideoRange": "HDR", "VideoRangeType": "HDR10"}
    hd = {"Type": "Video", "Index": 0, "Codec": "h264", "Width": 1920, "Height": 1080, "BitRate": 7_000_000, "VideoRange": "SDR"}
    truehd = {"Type": "Audio", "Index": 1, "Codec": "truehd", "Channels": 8, "BitRate": 4_000_000}
    eac3 = {"Type": "Audio", "Index": 1, "Codec": "eac3", "Channels": 6, "BitRate": 640_000}
    return [
        {"Id": "idle", "UserName": "Grandpa", "DeviceName": "Phone", "Client": "Jellyfin Mobile"},
        session(1, "Mum", "Living room", "Jellyfin Android TV", {"Name": "Paper Satellites", "Type": "Movie", "ProductionYear": 2024}, uhd, truehd, "Transcode", 2520, {
            "VideoCodec": "hevc", "AudioCodec": "aac", "Width": 1920, "Height": 804, "AudioChannels": 6, "Bitrate": 12_000_000, "Framerate": 94.0,
            "HardwareAccelerationType": "vaapi", "TranscodeReasons": ["VideoRangeTypeNotSupported", "AudioCodecNotSupported"],
        }),
        session(2, "Ture", "Ture's iPad", "Swiftfin", {"Name": "Entropy, Explained with Soup", "Type": "Episode", "SeriesName": "Kitchen Table Physics", "ParentIndexNumber": 2, "IndexNumber": 4}, hd, eac3, "DirectPlay", 600),
        session(3, "Ada", "Firefox", "Jellyfin Web", {"Name": "Low Water", "Type": "Episode", "SeriesName": "Tidewater", "ParentIndexNumber": 2, "IndexNumber": 1}, hd, eac3, "Transcode", 1300, {
            "VideoCodec": "h264", "AudioCodec": "aac", "IsVideoDirect": True, "AudioChannels": 2, "Bitrate": 7_200_000,
            "TranscodeReasons": ["AudioCodecNotSupported"],
        }, paused=True),
    ]


LOG = "FFmpeg.Transcode-2026-12-26_12-00-00_source1_1a2b3c4d.log"
LOG_TEXT = '{"Path":"/media/x.mkv"}\n\n/bin/ffmpeg -init_hw_device vaapi=va -i file:"/media/x.mkv" -vf "setparams=x,tonemap_opencl=format=nv12:p=bt709,hwmap" -y out.m3u8\n\n'

GET = {
    "/seerr/api/v1/request": requests,
    "/sonarr/api/v3/queue": sonarr_queue,
    "/sonarr/api/v3/series": series,
    "/sonarr/api/v3/wanted/missing": missing_tv,
    "/sonarr/api/v3/history/since": imports_tv,
    "/sonarr/api/v3/health": list,
    "/radarr/api/v3/queue": radarr_queue,
    "/radarr/api/v3/movie": movies,
    "/radarr/api/v3/wanted/missing": missing_movies,
    "/radarr/api/v3/history/since": imports_movies,
    "/radarr/api/v3/health": lambda: [{"type": "warning", "message": "Indexers unavailable due to failures: Old Harbour"}],
    "/prowlarr/api/v1/indexer": lambda: [
        {"id": n, "name": name, "enable": True} for n, name in enumerate(["Example Tracker", "Old Harbour", "Books & Co"])
    ],
    "/prowlarr/api/v1/indexerstatus": lambda: [{"indexerId": 1, "disabledTill": at(hours=-2)}],
    "/prowlarr/api/v1/health": list,
    "/qbittorrent/api/v2/torrents/info": torrents,
    "/jellyfin/Sessions": sessions,
    "/jellyfin/System/Logs": lambda: [{"Name": LOG, "DateCreated": at(minutes=40)}],
}


class Handler(BaseHTTPRequestHandler):
    def send(self, body, kind="application/json", status=200):
        if not isinstance(body, bytes):
            body = json.dumps(body).encode()
        self.send_response(status)
        self.send_header("Content-Type", kind)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        url = urlparse(self.path)
        parts = url.path.split("/")
        if url.path in GET:
            return self.send(GET[url.path]())
        if url.path == "/jellyfin/System/Logs/Log" and parse_qs(url.query).get("name") == [LOG]:
            return self.send(LOG_TEXT.encode(), "text/plain")
        if "mediacover" in parts:
            return self.send(poster(int(parts[-2]) + len(parts[1])), "image/png")
        if parts[1] == "seerr" and parts[-1].isdigit() and int(parts[-1]) in DETAILS:
            title, year = DETAILS[int(parts[-1])]
            name = {"title": title, "releaseDate": f"{year}-05-01"} if parts[-2] == "movie" else {"name": title}
            return self.send(name)
        return self.send({}, status=404)

    def do_POST(self):
        body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        if self.path == "/jellyfin/Users/AuthenticateByName":
            login = json.loads(body)
            if login["Username"] not in ("admin", "kid") or login["Pw"] != login["Username"]:
                return self.send({}, status=401)
            admin = login["Username"] == "admin"
            return self.send({"AccessToken": "x", "User": {"Policy": {"IsAdministrator": admin}}})
        return self.send({}, status=204 if self.path.endswith("Logout") else 404)

    def log_message(self, *_):
        pass


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 4200
    print(f"The fake services are on http://127.0.0.1:{port}")
    ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()
