#!/usr/bin/env python3
"""Writes the names of characters and light cones to `locales/names`, and the English text that exports
use to `src/export/TextMapEN.json`.

    python3 locales/names.py de ja      these languages
    python3 locales/names.py            English, and every language that has a file already

Run it when adding a language. The release workflow runs it for every language, so names from a game
update come with the next release. The names come from the game's data, which is 55 to 130 MB for each
language. That's why the few that are needed are kept in the repository, instead of downloaded on every
build.

English has more names than the others, because exports are always in English and name relic sets and
materials too. It's kept as the game has it, by hash and with markup. The window shows the English name
of anything that has no name in its language.
"""

import json
import re
import sys
import urllib.error
import urllib.request
from pathlib import Path

DATA = "https://raw.githubusercontent.com/DimbreathBot/TurnBasedGameData/main"
NAMES = Path(__file__).parent / "names"
ENGLISH = Path(__file__).parent.parent / "src" / "export" / "TextMapEN.json"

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


def write(file, texts):
    file.parent.mkdir(exist_ok=True)
    file.write_text(json.dumps(texts, ensure_ascii=False, indent=2) + "\n", encoding="utf-8", newline="\n")


def main():
    tags = sys.argv[1:] or sorted(file.stem for file in NAMES.glob("*.json"))
    unknown = [tag for tag in tags if tag not in GAME_LANGUAGES]
    if unknown:
        sys.exit(f"The game isn't in {', '.join(unknown)}. It's in {', '.join(GAME_LANGUAGES)}")

    avatars = download("ExcelOutput/AvatarConfig.json") + download("ExcelOutput/AvatarConfigLD.json")
    light_cones = download("ExcelOutput/EquipmentConfig.json")

    if not sys.argv[1:]:
        named = [avatar["AvatarName"] for avatar in avatars]
        named += [light_cone["EquipmentName"] for light_cone in light_cones]
        named += [relic_set["SetName"] for relic_set in download("ExcelOutput/RelicSetConfig.json")]
        named += [item["ItemName"] for item in download("ExcelOutput/ItemConfig.json") if item.get("ItemName")]
        texts = text_map("EN")
        english = {hash: texts[hash] for hash in sorted({str(name["Hash"]) for name in named}) if hash in texts}
        write(ENGLISH, english)
        print(f"English: {len(english)} texts")

    items = {avatar["AvatarID"]: avatar["AvatarName"] for avatar in avatars if avatar["AvatarID"] < FIRST_TRAILBLAZER_ID}
    items |= {light_cone["EquipmentID"]: light_cone["EquipmentName"] for light_cone in light_cones}
    items = {item: str(name["Hash"]) for item, name in items.items()}
    for tag in tags:
        texts = text_map(GAME_LANGUAGES[tag])
        # Names can contain markup, like "Silver Wolf LV.<unbreak>999</unbreak>"
        names = {str(item): re.sub("<[^>]*>", "", texts[hash]) for item, hash in sorted(items.items()) if texts.get(hash)}
        write(NAMES / f"{tag}.json", names)
        print(f"{tag}: {len(names)} of {len(items)} names")


main()
