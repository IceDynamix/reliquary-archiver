#!/usr/bin/env python3
"""Writes a language's names for characters and light cones to `locales/names`.

    python3 locales/names.py de ja      these languages
    python3 locales/names.py            every language that has a file already

Run it when adding a language. The release workflow runs it for every language, so names from a game
update come with the next release. The names come from the game's data, which is 55 to 130 MB for each
language. That's why the few names the window shows are kept in the repository, instead of downloaded on
every build.

English isn't here. Exports are always in English and need far more than the window does, such as relics
and their sets, so `build.rs` downloads the English text for every build. The window shows the English
name of anything that has no name here.
"""

import json
import re
import sys
import urllib.error
import urllib.request
from pathlib import Path

DATA = "https://raw.githubusercontent.com/DimbreathBot/TurnBasedGameData/main"
NAMES = Path(__file__).parent / "names"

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


def download(path):
    with urllib.request.urlopen(f"{DATA}/{path}") as response:
        return json.load(response)


def text_map(language):
    """The language's text map, which is in two files when it's too big for one"""
    try:
        return download(f"TextMap/TextMap{language}.json")
    except urllib.error.HTTPError as error:
        if error.code != 404:
            raise
    return {**download(f"TextMap/TextMap{language}_0.json"), **download(f"TextMap/TextMap{language}_1.json")}


def main():
    tags = sys.argv[1:] or sorted(file.stem for file in NAMES.glob("*.json"))
    unknown = [tag for tag in tags if tag not in GAME_LANGUAGES]
    if unknown:
        sys.exit(f"The game isn't in {', '.join(unknown)}. It's in {', '.join(GAME_LANGUAGES)}")
    if not tags:
        print("There are no languages yet")
        return

    items = {}
    for file in ("AvatarConfig", "AvatarConfigLD"):
        for avatar in download(f"ExcelOutput/{file}.json"):
            if avatar["AvatarID"] < FIRST_TRAILBLAZER_ID:
                items[avatar["AvatarID"]] = str(avatar["AvatarName"]["Hash"])
    for light_cone in download("ExcelOutput/EquipmentConfig.json"):
        items[light_cone["EquipmentID"]] = str(light_cone["EquipmentName"]["Hash"])

    NAMES.mkdir(exist_ok=True)
    for tag in tags:
        texts = text_map(GAME_LANGUAGES[tag])
        # Names can contain markup, like "Silver Wolf LV.<unbreak>999</unbreak>"
        names = {str(item): re.sub("<[^>]*>", "", texts[hash]) for item, hash in sorted(items.items()) if texts.get(hash)}
        file = NAMES / f"{tag}.json"
        file.write_text(json.dumps(names, ensure_ascii=False, indent=2) + "\n", encoding="utf-8", newline="\n")
        print(f"{tag}: {len(names)} of {len(items)} names")


main()
