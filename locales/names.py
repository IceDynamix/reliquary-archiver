#!/usr/bin/env python3
"""Moves the build to the latest game data, and writes the English names that exports use.

    python3 locales/names.py

`game-data-revision` pins the commit of the game's data that `build.rs` downloads. The names are kept in
`src/export/TextMapEN.json`, because they're 150 KB of a text file that is over 60 MB, too much to
download on every build. Both change together here, so that everything the game data has also has a name.

The release workflow runs this and commits the result, so nobody has to update the revision by hand.
"""

import json
import subprocess
import urllib.error
import urllib.request
from pathlib import Path

REPOSITORY = "DimbreathBot/TurnBasedGameData"
ROOT = Path(__file__).parent.parent
REVISION = ROOT / "game-data-revision"
ENGLISH = ROOT / "src" / "export" / "TextMapEN.json"


def latest_revision():
    # Not the API, which limits how often an address can ask
    command = ["git", "ls-remote", "--exit-code", f"https://github.com/{REPOSITORY}", "refs/heads/main"]
    return subprocess.run(command, check=True, stdout=subprocess.PIPE, text=True).stdout.split()[0]


def download(revision, path):
    url = f"https://raw.githubusercontent.com/{REPOSITORY}/{revision}/{path}"
    with urllib.request.urlopen(url, timeout=60) as response:
        return json.load(response)


def text_map(revision, language):
    """The language's text map, which is in two files when it's too big for one"""
    try:
        return download(revision, f"TextMap/TextMap{language}.json")
    except urllib.error.HTTPError as error:
        if error.code != 404:
            raise
    parts = [download(revision, f"TextMap/TextMap{language}_{part}.json") for part in (0, 1)]
    return parts[0] | parts[1]


def write(file, texts):
    file.parent.mkdir(exist_ok=True)
    file.write_text(json.dumps(texts, ensure_ascii=False, indent=2) + "\n", encoding="utf-8", newline="\n")


def english_names(revision, avatars, light_cones):
    """The names in exports, by hash and with markup, as the game has them"""
    named = [avatar["AvatarName"] for avatar in avatars]
    named += [light_cone["EquipmentName"] for light_cone in light_cones]
    named += [relic_set["SetName"] for relic_set in download(revision, "ExcelOutput/RelicSetConfig.json")]
    named += [item["ItemName"] for item in download(revision, "ExcelOutput/ItemConfig.json") if item.get("ItemName")]
    texts = text_map(revision, "EN")
    # Fails if one has no text, and `build.rs` would too
    return {key: texts[key] for key in sorted({str(name["Hash"]) for name in named})}


def main():
    revision = latest_revision()
    avatars = download(revision, "ExcelOutput/AvatarConfig.json") + download(revision, "ExcelOutput/AvatarConfigLD.json")
    light_cones = download(revision, "ExcelOutput/EquipmentConfig.json")
    english = english_names(revision, avatars, light_cones)

    # Only once everything is downloaded, so that a failure can't leave names of another revision
    write(ENGLISH, english)
    REVISION.write_text(revision + "\n", encoding="utf-8", newline="\n")
    print(f"Game data {revision}, {len(english)} English names")


if __name__ == "__main__":
    main()
