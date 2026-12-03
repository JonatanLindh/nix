"""Move what has landed on the NVMe to the drives, never losing a write.

usage: storage-mover LANDING QUARANTINE DRIVES [PINNED...]

LANDING is the pool's NVMe branch, QUARANTINE a directory on the same file
system outside the pool, DRIVES the data drives' pool (with rsync on PATH).
PINNED are folders in the pool (relative, like downloads) whose files stay
on the NVMe. What's been untouched for an hour moves, in one batch:

1. Files something has open are left. Through the pool, mergerfs holds the
   NVMe copy open for as long as a program has the file open. Hardlinked
   names move together or not at all: all of them must be here, and none
   open, and none in a PINNED folder. A torrent client closes files it
   isn't serving, so that a download it seeds (with its hardlink in the
   library) stays where peers' requests don't wake a drive; once it's
   removed from the client, the library's name alone moves.
2. One rsync copies the rest to DRIVES, keeping hardlinks. The pool still
   reads the NVMe copies (it looks there first), so the drive copies are
   invisible until step 3.
3. Each file still unchanged since before the copy and not open is renamed
   into QUARANTINE: one atomic step per file, after which the pool finds the
   drive copy and nothing can open the NVMe copy any more.
4. Each one in QUARANTINE that, checked again, is still unchanged and not
   open for writing is deleted. Nothing can reach it after this check (it has
   no path in the pool), so the check is final. A write that got in between
   steps 3 and 4 is caught here: both copies are then kept, and the mover
   exits with an error that names them. Nothing is lost either way.

Then empty folders untouched for an hour move to the drives too, except
PINNED ones and those in them.
"""

import os
import stat
import subprocess
import sys
import time
from collections import defaultdict

MIN_AGE = 3600


def open_files(root):
    """{path: open for writing?} for the files under root anything has open."""
    found = {}
    for pid in os.listdir("/proc"):
        if not pid.isdigit():
            continue
        fd_dir = f"/proc/{pid}/fd"
        try:
            fds = os.listdir(fd_dir)
        except OSError:
            continue
        for fd in fds:
            try:
                path = os.readlink(f"{fd_dir}/{fd}")
                if not path.startswith(root + "/"):
                    continue
                writable = True  # unless fdinfo says otherwise
                with open(f"/proc/{pid}/fdinfo/{fd}") as info:
                    for line in info:
                        if line.startswith("flags:"):
                            flags = int(line.split()[1], 8)
                            writable = flags & os.O_ACCMODE != os.O_RDONLY
            except OSError:
                continue
            found[path] = found.get(path, False) or writable
    return found


def content(st):
    """What a write changes (a rename changes ctime, so not that)."""
    return (st.st_ino, st.st_size, st.st_mtime_ns)


def lstat(path):
    try:
        return os.lstat(path)
    except FileNotFoundError:
        return None


def candidates(landing, quarantine, old):
    """{path: stat} of the files and symlinks untouched since old."""
    found = {}
    for dirpath, dirnames, filenames in os.walk(landing):
        dirnames[:] = [d for d in dirnames if os.path.join(dirpath, d) != quarantine]
        for name in filenames + dirnames:
            path = os.path.join(dirpath, name)
            st = lstat(path)
            if st and (stat.S_ISREG(st.st_mode) or stat.S_ISLNK(st.st_mode)) and st.st_mtime <= old:
                found[path] = st
    return found


def in_any(path, dirs):
    return any(path == d or path.startswith(d + "/") for d in dirs)


def groups(files, held, pinned):
    """The files in movable groups: hardlinked names together, all of them here, none open or pinned."""
    by_inode = defaultdict(list)
    for path, st in files.items():
        by_inode[st.st_ino].append(path)
    for paths in by_inode.values():
        if (
            len(paths) == files[paths[0]].st_nlink
            and not any(p in held for p in paths)
            and not any(in_any(p, pinned) for p in paths)
        ):
            yield paths


def copied(src, dst, st):
    """Whether dst is a complete copy of src as it was (st)."""
    have = lstat(dst)
    if have is None:
        return False
    if stat.S_ISLNK(st.st_mode):
        return stat.S_ISLNK(have.st_mode) and os.readlink(dst) == os.readlink(src)
    return have.st_size == st.st_size and int(have.st_mtime) == int(st.st_mtime)


def main(landing, quarantine, drives, pinned=()):
    pinned = [os.path.join(landing, p) for p in pinned]
    os.makedirs(quarantine, exist_ok=True)
    old = time.time() - MIN_AGE
    errors = []

    files = candidates(landing, quarantine, old)
    batch = [g for g in groups(files, open_files(landing), pinned)]
    left = len(files) - sum(len(g) for g in batch)

    # 2. Copy
    rels = [os.path.relpath(p, landing) for g in batch for p in g]
    if rels:
        copy = subprocess.run(
            ["rsync", "-aHAX", "--from0", "--files-from=-", "./", f"{drives}/"],
            cwd=landing,
            input=b"".join(r.encode() + b"\0" for r in rels),
        )
        if copy.returncode != 0:
            errors.append(f"rsync exited {copy.returncode}; what it didn't copy stays on the NVMe")

    # 3. Switch over what's unchanged, complete on the drives and not open
    held = open_files(landing)
    parked = {}  # quarantined path: (original path, stat before the copy)
    run = time.time_ns()
    for group in batch:
        ok = all(
            (now := lstat(p)) is not None
            and (now.st_ctime_ns, *content(now)) == (files[p].st_ctime_ns, *content(files[p]))
            and p not in held
            and copied(p, os.path.join(drives, os.path.relpath(p, landing)), files[p])
            for p in group
        )
        if not ok:
            left += len(group)  # the next run copies it again
            continue
        for p in group:
            q = os.path.join(quarantine, f"{run}-{len(parked)}")
            os.rename(p, q)
            parked[q] = (p, files[p])

    # 4. Delete what nothing wrote to or holds for writing since
    held = open_files(quarantine)
    for q, (p, before) in parked.items():
        if content(os.lstat(q)) == content(before) and not held.get(q, False):
            os.unlink(q)
        else:
            errors.append(
                f"{os.path.relpath(p, landing)}: written to while moving. The pool now "
                f"shows the copy on the drives; the NVMe copy, which may be newer, is {q}"
            )

    # Empty folders: keep them in the pool, on the drives. rmdir fails, and
    # leaves it, if something was created in it meanwhile.
    for dirpath, _, _ in os.walk(landing, topdown=False):
        if dirpath == landing or in_any(dirpath, [quarantine, *pinned]):
            continue
        try:
            if os.listdir(dirpath) or os.lstat(dirpath).st_mtime > old:
                continue
            os.makedirs(os.path.join(drives, os.path.relpath(dirpath, landing)), exist_ok=True)
            os.rmdir(dirpath)
        except OSError:
            continue

    moved = len(parked) - sum(1 for e in errors if "written to while moving" in e)
    print(f"moved {moved} files to the drives, left {left} in use or pinned")
    for error in errors:
        print(error, file=sys.stderr)
    return 1 if errors else 0


if __name__ == "__main__":
    if len(sys.argv) < 4 or any(os.path.isabs(p) or ".." in p.split("/") for p in sys.argv[4:]):
        sys.exit(__doc__)
    landing, quarantine, drives = (os.path.abspath(a) for a in sys.argv[1:4])
    sys.exit(main(landing, quarantine, drives, [p.strip("/") for p in sys.argv[4:]]))
