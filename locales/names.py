#!/usr/bin/env python3
"""Moves the build to the latest game data, and writes the names of what's in it.

    python3 locales/names.py            moves to the latest data, and writes the names of every language
    python3 locales/names.py de ja      adds these languages, from the data the build is on

`game-data-revision` pins the commit of the game's data that `build.rs` downloads. The names are kept in
the repository, because the game's text is 55 to 130 MB for each language, too much to download on every
build. All of them change together with the revision, so that everything the game data has also has a name.

The release workflow runs this and commits the result, so nobody has to update the revision by hand.

English is in `src/export/TextMapEN.json`. It has more names than the others in `locales/names`, because
exports are always in English and name relic sets and materials too. It's kept as the game has it, by hash
and with markup. The window shows the English name of anything that has no name in its language.
"""

import json
import re
import subprocess
import sys
import urllib.error
import urllib.request
from pathlib import Path

REPOSITORY = "DimbreathBot/TurnBasedGameData"
ROOT = Path(__file__).parent.parent
REVISION = ROOT / "game-data-revision"
ENGLISH = ROOT / "src" / "export" / "TextMapEN.json"
NAMES = ROOT / "locales" / "names"

# Language codes used by the game's data
GAME_LANGUAGES = {
    "de": "DE",
    "es": "ES",
    "fr": "FR",
    "id": "ID",
    "ja": "JP",
    "ko": "KR",
    "pt": "PT",
    "ru": "RU",
    "th": "TH",
    "vi": "VI",
    # Without a region, so that every region finds them: zh-CN and zh-SG, zh-TW and zh-HK
    "zh": "CHS",
    "zh-Hant": "CHT",
}

# The Trailblazer is named after the player, so the data has no name for them. They aren't in warps either
FIRST_TRAILBLAZER_ID = 8001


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


def translated_names(revision, tag, avatars, light_cones):
    """The language's names of characters and light cones, by their id"""
    items = {avatar["AvatarID"]: avatar["AvatarName"] for avatar in avatars if avatar["AvatarID"] < FIRST_TRAILBLAZER_ID}
    items |= {light_cone["EquipmentID"]: light_cone["EquipmentName"] for light_cone in light_cones}
    texts = text_map(revision, GAME_LANGUAGES[tag])
    names = {str(item): texts.get(str(name["Hash"])) for item, name in sorted(items.items())}
    # Names can contain markup, like "Silver Wolf LV.<unbreak>999</unbreak>"
    names = {item: re.sub("<[^>]*>", "", name) for item, name in names.items() if name}
    print(f"{tag}: {len(names)} of {len(items)} names")
    return names


def main():
    added = sys.argv[1:]
    unknown = [tag for tag in added if tag not in GAME_LANGUAGES]
    if unknown:
        sys.exit(
            f"The game isn't in {', '.join(unknown)}, only in {', '.join(GAME_LANGUAGES)}. "
            "Other languages show the English names: list them with `names: false` in src/i18n.rs"
        )

    revision = REVISION.read_text(encoding="utf-8").strip() if added else latest_revision()
    tags = added or sorted(file.stem for file in NAMES.glob("*.json"))
    avatars = download(revision, "ExcelOutput/AvatarConfig.json") + download(revision, "ExcelOutput/AvatarConfigLD.json")
    light_cones = download(revision, "ExcelOutput/EquipmentConfig.json")
    files = {NAMES / f"{tag}.json": translated_names(revision, tag, avatars, light_cones) for tag in tags}
    if not added:
        files[ENGLISH] = english_names(revision, avatars, light_cones)
        print(f"Game data {revision}, {len(files[ENGLISH])} English names")

    # Only once everything is downloaded, so that a failure can't leave names of another revision
    for file, names in files.items():
        write(file, names)
    if not added:
        REVISION.write_text(revision + "\n", encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
