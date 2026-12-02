#!/usr/bin/env python3
"""Stage tracked and untracked source into one Windows-local build cache.
Never copy node_modules or target from WSL. Preserve native build caches.
"""
from pathlib import Path
import hashlib
import json
import shutil
import subprocess
import sys

root = Path(__file__).resolve().parents[2]
destination = Path(sys.argv[1])
if not str(destination).startswith('/mnt/c/') or len(str(destination)) > 100:
    raise SystemExit('Use a short Windows-local destination under /mnt/c/')
files = subprocess.check_output(['git', 'ls-files', '-co', '--exclude-standard', '-z'], cwd=root).decode().split('\0')
manifest = {}
for name in sorted(set(filter(None, files))):
    source = root / name
    if not source.is_file() or any(p in {'target', 'node_modules', 'dist', '.git'} for p in source.relative_to(root).parts):
        continue
    data = source.read_bytes()
    manifest[name] = hashlib.sha256(data).hexdigest()
    target = destination / name
    if target.is_file() and hashlib.sha256(target.read_bytes()).hexdigest() == manifest[name]:
        continue
    target.parent.mkdir(parents=True, exist_ok=True)
    shutil.copy2(source, target)
previous_path = destination / '.bridge-source-manifest.json'
if previous_path.exists():
    previous = json.loads(previous_path.read_text())
    for name in previous.keys() - manifest.keys():
        stale = destination / name
        if stale.is_file() and '..' not in Path(name).parts:
            stale.unlink()
previous_path.write_text(json.dumps(manifest, sort_keys=True, indent=2) + '\n')
print(f'Staged {len(manifest)} source files to {destination}; native caches retained.')
