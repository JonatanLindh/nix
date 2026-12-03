"""Tests for mover.py, each race forced at the moment it matters.

Run: nix shell nixpkgs#rsync -c python3 -I modules/den/aspects/storage/pool/test_mover.py
"""

import os
import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).parent))
import mover  # noqa: E402

OLD = time.time() - 2 * mover.MIN_AGE


class MoverTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        root = Path(self.tmp.name)
        self.landing, self.quarantine, self.drives = (root / n for n in ("landing", "moving", "drives"))
        self.landing.mkdir()
        self.drives.mkdir()

    def tearDown(self):
        self.tmp.cleanup()

    def put(self, rel, text="data", old=True):
        path = self.landing / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)
        if old:
            os.utime(path, (OLD, OLD))
        return path

    def run_mover(self, pinned=()):
        return mover.main(str(self.landing), str(self.quarantine), str(self.drives), pinned)

    def parked(self):
        return list(self.quarantine.iterdir())

    def test_moves_old_files_and_folders_and_leaves_new_ones(self):
        self.put("show/e1", "one")
        self.put("new", old=False)
        (self.landing / "empty").mkdir()
        os.utime(self.landing / "empty", (OLD, OLD))

        self.assertEqual(self.run_mover(), 0)
        self.assertEqual((self.drives / "show/e1").read_text(), "one")
        self.assertFalse((self.landing / "show/e1").exists())
        self.assertTrue((self.landing / "new").exists())
        self.assertTrue((self.drives / "empty").is_dir())
        self.assertFalse((self.landing / "empty").exists())
        self.assertEqual(self.parked(), [])

    def test_skips_open_files(self):
        path = self.put("seeding")
        with open(path):
            self.assertEqual(self.run_mover(), 0)
        self.assertTrue(path.exists())

    def test_skips_a_file_written_during_the_copy(self):
        path = self.put("busy", "old")
        run = mover.subprocess.run

        def copy_then_write(*args, **kwargs):
            result = run(*args, **kwargs)
            path.write_text("newer")
            return result

        with mock.patch.object(mover.subprocess, "run", copy_then_write):
            self.assertEqual(self.run_mover(), 0)
        self.assertEqual(path.read_text(), "newer")
        self.assertEqual(self.parked(), [])

    def test_keeps_both_copies_when_written_after_the_switch(self):
        self.put("race", "old")
        rename = os.rename

        def rename_then_write(src, dst):
            rename(src, dst)
            # A program that had it open, writing just after the switch
            Path(dst).write_text("written after the switch")

        with mock.patch.object(mover.os, "rename", rename_then_write):
            self.assertEqual(self.run_mover(), 1)
        self.assertEqual((self.drives / "race").read_text(), "old")
        [kept] = self.parked()
        self.assertEqual(kept.read_text(), "written after the switch")

    def test_keeps_the_copy_when_opened_for_writing_after_the_switch(self):
        self.put("race")
        rename = os.rename
        held = []

        def rename_then_open(src, dst):
            rename(src, dst)
            held.append(open(dst, "a"))

        with mock.patch.object(mover.os, "rename", rename_then_open):
            self.assertEqual(self.run_mover(), 1)
        held[0].close()
        self.assertEqual(len(self.parked()), 1)

    def test_deletes_a_copy_only_being_read_after_the_switch(self):
        self.put("playing", "film")
        rename = os.rename
        held = []

        def rename_then_read(src, dst):
            rename(src, dst)
            held.append(open(dst))

        with mock.patch.object(mover.os, "rename", rename_then_read):
            self.assertEqual(self.run_mover(), 0)
        # The reader still reads it after the delete
        self.assertEqual(held[0].read(), "film")
        held[0].close()
        self.assertEqual(self.parked(), [])
        self.assertEqual((self.drives / "playing").read_text(), "film")

    def test_keeps_hardlinks(self):
        film = self.put("downloads/film", "film")
        (self.landing / "library").mkdir()
        os.link(film, self.landing / "library/film")

        self.assertEqual(self.run_mover(), 0)
        self.assertEqual(os.stat(self.drives / "downloads/film").st_ino, os.stat(self.drives / "library/film").st_ino)
        self.assertFalse(film.exists())

    def test_leaves_hardlinks_together_when_one_is_open(self):
        film = self.put("downloads/film")
        (self.landing / "library").mkdir()
        os.link(film, self.landing / "library/film")

        with open(film):
            self.assertEqual(self.run_mover(), 0)
        self.assertTrue((self.landing / "library/film").exists())
        self.assertFalse((self.drives / "library/film").exists())

    def test_leaves_hardlinks_with_a_name_outside(self):
        film = self.put("film")
        os.link(film, Path(self.tmp.name) / "elsewhere")

        self.assertEqual(self.run_mover(), 0)
        self.assertTrue(film.exists())

    def test_leaves_a_pinned_download_and_its_library_hardlink(self):
        film = self.put("downloads/qbittorrent/radarr/film.mkv", "film")
        (self.landing / "media/movies").mkdir(parents=True)
        os.link(film, self.landing / "media/movies/film.mkv")
        self.put("media/shows/e1.mkv", "one")

        self.assertEqual(self.run_mover(pinned=["downloads"]), 0)
        # Closed, but still seeding: both names stay on the NVMe
        self.assertTrue(film.exists())
        self.assertTrue((self.landing / "media/movies/film.mkv").exists())
        self.assertFalse((self.drives / "media/movies/film.mkv").exists())
        # Everything else moves as before
        self.assertEqual((self.drives / "media/shows/e1.mkv").read_text(), "one")

    def test_moves_the_library_copy_once_the_download_is_removed(self):
        film = self.put("downloads/qbittorrent/radarr/film.mkv", "film")
        (self.landing / "media/movies").mkdir(parents=True)
        os.link(film, self.landing / "media/movies/film.mkv")
        film.unlink()  # The torrent is removed after seeding
        os.utime(film.parent, (OLD, OLD))

        self.assertEqual(self.run_mover(pinned=["downloads"]), 0)
        self.assertEqual((self.drives / "media/movies/film.mkv").read_text(), "film")
        # The pinned folder stays, even empty
        self.assertTrue(film.parent.is_dir())
        self.assertFalse((self.drives / "downloads").exists())

    def test_pins_only_the_named_folder(self):
        self.put("downloads-old/x", "x")

        self.assertEqual(self.run_mover(pinned=["downloads"]), 0)
        self.assertTrue((self.drives / "downloads-old/x").exists())

    def test_moves_many_files_with_one_copy(self):
        for i in range(200):
            self.put(f"photos/{i}.jpg", str(i))
        run = mover.subprocess.run
        calls = []

        def count(*args, **kwargs):
            calls.append(args)
            return run(*args, **kwargs)

        with mock.patch.object(mover.subprocess, "run", count):
            self.assertEqual(self.run_mover(), 0)
        self.assertEqual(len(calls), 1)
        self.assertEqual(len(list((self.drives / "photos").iterdir())), 200)
        self.assertFalse((self.landing / "photos").exists() and any((self.landing / "photos").iterdir()))


if __name__ == "__main__":
    unittest.main()
