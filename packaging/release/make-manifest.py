#!/usr/bin/env python3
"""Write latest.json (update manifest) for the files of a release.

Usage: make-manifest.py <version> <dist-dir> [notes-file]
The manifest is then signed with `codemind update sign dist/latest.json`
(key in CODEMIND_SIGNING_KEY). Both files are uploaded to the release.
"""
import datetime, hashlib, json, os, re, sys

REPO = os.environ.get("GITHUB_REPOSITORY", "littlefarm7/codemind")

def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()

def main():
    version, dist = sys.argv[1], sys.argv[2]
    notes = open(sys.argv[3], encoding="utf-8").read() if len(sys.argv) > 3 else ""
    base = f"https://github.com/{REPO}/releases/download/v{version}"
    platforms = {}
    rules = [
        (r"-x86_64\.AppImage$", ["linux-x86_64"], "appimage"),
        (r"-aarch64\.AppImage$", ["linux-aarch64"], "appimage"),
        (r"-windows-x64\.msi$", ["windows-x86_64"], "msi"),
        (r"-windows-arm64\.msi$", ["windows-aarch64"], "msi"),
        (r"-macos-universal\.dmg$", ["macos-aarch64", "macos-x86_64"], "dmg"),
    ]
    for name in sorted(os.listdir(dist)):
        path = os.path.join(dist, name)
        for pat, tags, kind in rules:
            if re.search(pat, name):
                asset = {"url": f"{base}/{name}", "sha256": sha256(path), "kind": kind, "size": os.path.getsize(path)}
                for t in tags:
                    platforms[t] = asset
    if not platforms:
        sys.exit("nenhum pacote reconhecido em " + dist)
    manifest = {
        "version": version,
        "date": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
        "notes": notes,
        "platforms": platforms,
    }
    out = os.path.join(dist, "latest.json")
    with open(out, "w", encoding="utf-8") as f:
        json.dump(manifest, f, indent=2, ensure_ascii=False)
    print(f"{out}: {', '.join(sorted(platforms))}")

if __name__ == "__main__":
    main()
