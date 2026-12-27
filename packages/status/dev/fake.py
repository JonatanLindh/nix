"""Every service the status pages ask, faked on one port, with something in
every state. For working on the pages: see ../README.md.

    python3 fake.py [port]

Removing things works, until it's started again; /changes has what was
changed, in order.

Anyone can log in as "admin" (password "admin"), an administrator, or as
"kid" (password "kid"), who isn't one, and who is Ada in Seerr.
"""

import datetime
import json
import os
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


ADMIN, KID = "a" * 32, "b" * 32
PRIVATE = "Members Only"
CHANGES = []
# What was removed since it started, by kind
GONE = {kind: set() for kind in ("request", "series", "movie", "queue", "file", "torrent")}
UNMONITORED = set()  # (series, season)
TAGS = {}  # by hash
REPLACED = set()  # Episodes and films whose file is another one now
# Where the files to choose between are; dev/mediainfo knows what's in them
FILES = os.environ.get("FAKE_FILES", "/fake")
LOWER = "Not a Custom Format upgrade for existing file(s). New: [AMZN] (2280) do not improve on Existing: [HMAX] (2350)"
# Torrents of what's here, by (series, season): hash, indexer
SOURCES = {(1, 2): ("HASH50", PRIVATE), (6, 1): ("HASH60", "Example Tracker"), (6, 2): ("HASH61", PRIVATE)}


def episode_id(series, season, number):
    """Its file's id too."""
    return series * 10000 + season * 100 + number


def file_id(item):
    return item + 500_000 if item in REPLACED else item


def stored(item):
    name = "new.mkv" if item in REPLACED else "here.mkv"
    return {"id": file_id(item), "path": f"{FILES}/{name}", "size": 4 * GB, "customFormatScore": 2350}


def importable(download, **what):
    return [
        {
            "path": f"{FILES}/new.mkv",
            "size": 7 * GB,
            "quality": {"quality": {"id": 18}, "revision": {"version": 2}},
            "languages": [{"id": 1}],
            "releaseGroup": "GROUP",
            "indexerFlags": 0,
            "customFormatScore": 2280,
            "downloadId": download,
            "rejections": [{"reason": LOWER, "type": "permanent"}],
        }
        | what
    ]


def importable_tv(query):
    item = episode_id(4, 1, 5)
    episode = {"id": item, "episodeNumber": 5, "seasonNumber": 1, "episodeFileId": file_id(item)}
    download = query["downloadId"][0]
    return importable(download, series={"id": 4, "originalLanguage": {"id": 1, "name": "English"}}, episodes=[episode], releaseType="singleEpisode") if download == "HASH41" else []


def importable_movie(query):
    return importable("HASH2", movie={"id": 2}) if query["downloadId"][0] == "HASH2" else []


def here(series, season, count):
    """The numbers of the episodes that are here."""
    numbers = (4, 7) if (series, season) == (6, 2) else range(1, count + 1)
    return [n for n in numbers if episode_id(series, season, n) not in GONE["file"]]


def movies():
    return [m for m in all_movies() if m["id"] not in GONE["movie"]]


def film_file(i):
    return {"id": i, "size": (20 + i * 9) * GB, "dateAdded": at(days=i * 12)} | quality("Bluray-2160p", "DV HDR10")


def quality(name, dynamic_range=""):
    return {"quality": {"quality": {"name": name}}, "mediaInfo": {"videoDynamicRangeType": dynamic_range}}


def all_movies():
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
        | ({"movieFile": film_file(i)} if more.get("hasFile") else {})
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
                    "monitored": (i, n) not in UNMONITORED,
                    "statistics": {
                        "episodeFileCount": len(here(i, n, count)),
                        "sizeOnDisk": len(here(i, n, count)) * 2 * GB,
                        "episodeCount": len(here(i, n, count)) if (i, n) in UNMONITORED else out,
                        "totalEpisodeCount": total,
                        "previousAiring": at(days=12),
                    }
                    | ({"nextAiring": at(days=-3)} if total > out else {}),
                }
                for n, count, out, total in seasons
            ],
        }
        for i, title, seasons in SERIES
        if i not in GONE["series"]
    ]


def of_series(query):
    wanted = int(query["seriesId"][0])
    return wanted, next(seasons for i, _, seasons in SERIES if i == wanted)


def episodes(query):
    i, seasons = of_series(query)
    return [
        {
            "id": episode_id(i, season, n),
            "seriesId": i,
            "seasonNumber": season,
            "episodeNumber": n,
            "episodeFileId": file_id(episode_id(i, season, n)) if n in here(i, season, count) else 0,
            "monitored": (i, season) not in UNMONITORED,
            "airDateUtc": at(days=12) if n <= out else at(days=-3),
        }
        for season, count, out, total in seasons
        for n in range(1, total + 1)
    ]


def episode_files(query):
    return [
        {"id": e["episodeFileId"], "seasonNumber": e["seasonNumber"], "size": 2 * GB, "dateAdded": at(days=e["seriesId"] * 5, minutes=30)}
        | quality("WEBDL-1080p", "HDR10" if e["seasonNumber"] == 2 else "")
        for e in episodes(query)
        if e["episodeFileId"]
    ]


def event(kind, download, episode=None, indexer=None):
    return {"id": 1, "eventType": kind, "date": at(minutes=30), "downloadId": download, "episodeId": episode, "data": {"indexer": indexer}}


def series_history(query):
    i, _ = of_series(query)
    events = [event("grabbed", q["downloadId"], q["episodeId"], q["indexer"]) for q in all_sonarr_queue() if q["seriesId"] == i]
    for e in episodes(query):
        source = SOURCES.get((i, e["seasonNumber"]))
        if e["episodeFileId"] and source:
            events += [event("grabbed", source[0], e["id"], source[1]), event("downloadFolderImported", source[0], e["id"])]
    return events


def movie_history(query):
    i = int(query["movieId"][0])
    return [event("grabbed", q["downloadId"], None, q["indexer"]) for q in all_radarr_queue() if q["movieId"] == i]


def jellyfin_items(query):
    """What there is, or with a user, what they watched. It doesn't have Harrow Lane."""
    who, state = query.get("userId", [None])[0], query.get("filters", [None])[0]
    # As Jellyfin does with films in a collection, unless told not to
    grouped = (2, 7) if query.get("collapseBoxSetItems") != ["false"] else ()
    if not who:
        shows = [{"Id": f"show{i}", "Type": "Series", "ProviderIds": {"Tvdb": str(200 + i)}} for i, *_ in SERIES if i != 4]
        return {"Items": shows + [{"Id": f"film{i}", "Type": "Movie", "ProviderIds": {"Tmdb": str(100 + i)}} for i, *_ in MOVIES if i not in grouped]}

    def episode(show, season, ago):
        return {"Id": "x", "Type": "Episode", "SeriesId": f"show{show}", "ParentIndexNumber": season, "UserData": {"LastPlayedDate": ago}}

    watched = {
        ("mum", "IsPlayed"): [episode(1, 1, at(days=40)), episode(2, 1, at(days=3)), episode(6, 1, at(days=400))],
        ("mum", "IsResumable"): [{"Id": "film2", "Type": "Movie", "UserData": {"LastPlayedDate": at(minutes=5)}}],
        (KID, "IsPlayed"): [episode(1, 1, at(days=9)), episode(1, 2, at(hours=2))],
    }
    return {"Items": watched.get((who, state), [])}


def movie_files(query):
    i = int(query["movieId"][0])
    return [stored(i) | film_file(i) | {"id": file_id(i)} for m in movies() if m["id"] == i and m.get("hasFile")]


def indexers():
    criteria = {"Example Tracker": None, PRIVATE: 20160}
    return [{"name": n, "fields": [{"name": "seedCriteria.seedTime", "value": v}]} for n, v in criteria.items()]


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
            if (6, 2) not in UNMONITORED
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


def left(queue):
    return {"records": [q for q in queue if q["id"] not in GONE["queue"]]}


def sonarr_queue():
    return left(all_sonarr_queue())


def all_sonarr_queue():
    pack = [
        queued(20 + n, "Tidewater.S02E04-E08.1080p.WEB.H264-GROUP", 14, moving(0.62), downloadId="HASH20", indexer=PRIVATE, seriesId=1, seasonNumber=2)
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
    worse = queued(
        41,
        "Harrow.Lane.S01E05.REPACK.2160p.AMZN.WEB-DL.H.265-GROUP",
        7,
        1,
        seriesId=4,
        seasonNumber=1,
        indexer=PRIVATE,
        status="completed",
        trackedDownloadState="importBlocked",
        trackedDownloadStatus="warning",
        statusMessages=[{"title": "x", "messages": [LOWER.replace("file", "episode file")]}],
        episode={"seasonNumber": 1, "episodeNumber": 5},
    )
    queue = [*pack, *singles, blocked, worse]
    return [q | {"episodeId": episode_id(q["seriesId"], q["seasonNumber"], q["episode"]["episodeNumber"])} for q in queue]


def radarr_queue():
    return left(all_radarr_queue())


def all_radarr_queue():
    return [
            queued(1, "The.Glass.Harbour.2025.2160p.UHD.BluRay.REMUX.HDR.HEVC.TrueHD.7.1-GROUP", 62, moving(0.34), movieId=1),
            queued(4, "A.Quiet.Orchard.1987.1080p.BluRay.x264-GROUP", 11, 0.08, movieId=4),
            queued(5, "Salt.and.Static.2026.1080p.WEB.H264-GROUP", 8, 1, movieId=5, status="completed", trackedDownloadState="importing"),
            queued(2, "Paper.Satellites.2024.REPACK.2160p.AMZN.WEB-DL.H.265-GROUP", 7, 1, movieId=2, status="completed", trackedDownloadState="importBlocked",
                   trackedDownloadStatus="warning", statusMessages=[{"title": "x", "messages": [LOWER.replace("file", "movie file")]}]),
    ]


def torrent(i, size, done, state="downloading", speed=0, eta=8640000, seeds=0, known=0, quiet=0):
    now = int(datetime.datetime.now(datetime.UTC).timestamp())
    return {
        "hash": f"hash{i}",
        "name": f"Release.{i}.1080p.WEB.H264-GROUP",
        "tags": TAGS.get(f"hash{i}", ""),
        "downloaded": int(size * GB * done),
        "seeding_time": 2 * 24 * 3600 if done >= 1 else 0,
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


def torrents(query):
    wanted = query.get("hashes", [None])[0]
    return [t for t in all_torrents() if t["hash"] not in GONE["torrent"] and wanted in (None, t["hash"])]


def all_torrents():
    return [
        torrent(1, 62, moving(0.34), speed=23_400_000, eta=1740, seeds=14, known=61),
        torrent(4, 11, 0.08, state="stalledDL", seeds=0, known=1, quiet=9 * 3600),
        torrent(5, 8, 1, state="stalledUP"),
        torrent(2, 7, 1, state="uploading"),
        torrent(41, 7, 1, state="uploading"),
        torrent(20, 14, moving(0.62), speed=8_100_000, eta=660, seeds=22, known=140),
        torrent(31, 6, moving(0.41), speed=3_200_000, eta=1100, seeds=5, known=9),
        torrent(32, 6, moving(0.12), speed=1_100_000, eta=4800, seeds=2, known=4),
        torrent(33, 6, 0, state="queuedDL"),
        torrent(50, 6, 1, state="uploading"),
        torrent(60, 20, 1, state="uploading"),
        torrent(61, 4, 1, state="uploading"),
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
        "requestedBy": {"displayName": who, "jellyfinUserId": KID if who == "Ada" else None},
    }


def requests():
    return {"results": [r for r in all_requests() if r["id"] not in GONE["request"]]}


def all_requests():
    return [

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
    "/sonarr/api/v3/episode": episodes,
    "/sonarr/api/v3/episodefile": episode_files,
    "/sonarr/api/v3/history/series": series_history,
    "/sonarr/api/v3/indexer": indexers,
    "/sonarr/api/v3/manualimport": importable_tv,
    "/sonarr/api/v3/command/1": lambda: {"id": 1, "status": "completed"},
    "/radarr/api/v3/manualimport": importable_movie,
    "/radarr/api/v3/command/1": lambda: {"id": 1, "status": "completed"},
    "/radarr/api/v3/moviefile": movie_files,
    "/radarr/api/v3/history/movie": movie_history,
    "/radarr/api/v3/indexer": indexers,
    "/changes": lambda: CHANGES,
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
    "/jellyfin/Items": jellyfin_items,
    "/jellyfin/Users": lambda: [{"Id": "mum", "Name": "Mum"}, {"Id": KID, "Name": "Ada"}],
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
            get, query = GET[url.path], parse_qs(url.query)
            takes_query = get in (
                episodes,
                episode_files,
                series_history,
                movie_history,
                movie_files,
                jellyfin_items,
                torrents,
                importable_tv,
                importable_movie,
            )
            return self.send(get(query) if takes_query else get())
        if url.path.startswith("/sonarr/api/v3/series/"):
            return self.send(next(s for s in series() if s["id"] == int(parts[-1])))
        if url.path.startswith("/sonarr/api/v3/episodefile/"):
            return self.send(stored(int(parts[-1]) % 500_000))
        if url.path.startswith("/sonarr/api/v3/episode/"):
            return self.send({"id": int(parts[-1]), "episodeFileId": file_id(int(parts[-1]))})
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
            user = {"Id": ADMIN if admin else KID, "Name": login["Username"], "Policy": {"IsAdministrator": admin}}
            return self.send({"AccessToken": "x", "User": user})
        if self.path.endswith("/api/v3/command"):
            command = json.loads(body)
            CHANGES.append([f"POST {self.path}", command])
            for file in command["files"]:
                REPLACED.update(file.get("episodeIds") or [file["movieId"]])
                GONE["queue"].add(int(file["downloadId"].removeprefix("HASH")))
            return self.send({"id": 1, "status": "queued"}, status=201)
        if self.path.startswith("/qbittorrent/api/v2/torrents/"):
            action, form = self.path.split("/")[-1], {k: v[0] for k, v in parse_qs(body.decode()).items()}
            CHANGES.append([action, form])
            if action == "delete":
                GONE["torrent"].add(form["hashes"])
            if action == "addTags":
                TAGS[form["hashes"]] = form["tags"]
            return self.send(b"", "text/plain")
        return self.send({}, status=204 if self.path.endswith("Logout") else 404)

    def change(self):
        body = json.loads(self.rfile.read(int(self.headers.get("Content-Length") or 0)) or "null")
        path = urlparse(self.path).path
        kind, last = path.split("/")[-2:]
        CHANGES.append([f"{self.command} {self.path}", body if kind != "series" else None])
        return path, kind, last, body

    def do_PUT(self):
        _, kind, last, body = self.change()
        if kind == "series":
            UNMONITORED.update((int(last), s["seasonNumber"]) for s in body["seasons"] if not s["monitored"])
        self.send({})

    def do_DELETE(self):
        _, kind, last, body = self.change()
        if last == "bulk":
            GONE["file" if kind == "episodefile" else kind].update(body.get("ids") or body["episodeFileIds"])
        else:
            GONE[kind].add(int(last))
        self.send({})

    def log_message(self, *_):
        pass


if __name__ == "__main__":
    port = int(sys.argv[1]) if len(sys.argv) > 1 else 4200
    print(f"The fake services are on http://127.0.0.1:{port}")
    ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()
