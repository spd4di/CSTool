"""Unit tests for Bilibili CS2 POV catalog parser and importer."""

from __future__ import annotations

import json
from pathlib import Path
import sys
import tempfile
import unittest

TOOLS_DIR = Path(__file__).resolve().parent
sys.path.insert(0, str(TOOLS_DIR))

from sync_pov_catalog import (  # noqa: E402
    load_from_json_file,
    main,
    merge_catalog,
    parse_pov_title,
    sign_wbi_params,
)


class TestSyncPovCatalog(unittest.TestCase):
    def test_parse_english_and_chinese_titles(self) -> None:
        self.assertEqual(
            parse_pov_title("【CS2 POV】donk 荒漠迷城 Mirage 34杀统治全场 Demo"),
            ("donk", "de_mirage"),
        )
        self.assertEqual(
            parse_pov_title("m0NESY Inferno 炼狱小镇 vs Vitality - BLAST"),
            ("m0NESY", "de_inferno"),
        )
        self.assertEqual(
            parse_pov_title("ZywOo 炙热沙城2 Dust2 个人视角"),
            ("ZywOo", "de_dust2"),
        )
        self.assertEqual(
            parse_pov_title("ropz 远古遗迹 1v4 残局教学"),
            ("ropz", "de_ancient"),
        )
        self.assertEqual(
            parse_pov_title("kyousuke Nuke 核子危机 Faceit 4000分"),
            ("kyousuke", "de_nuke"),
        )
        self.assertEqual(
            parse_pov_title("NewPlayer99 Anubis POV Demo"),
            ("NewPlayer99", "de_anubis"),
        )
        self.assertEqual(
            parse_pov_title("IEM Katowice 2026 Spirit vs NAVI - SomeNewPro Inferno POV"),
            ("SomeNewPro", "de_inferno"),
        )
        self.assertEqual(
            parse_pov_title("TYLOO JamYoung Ancient 远古遗迹 POV"),
            ("JamYoung", "de_ancient"),
        )
        self.assertEqual(
            parse_pov_title("MyCustomStar Mirage POV", extra_players=["MyCustomStar"]),
            ("MyCustomStar", "de_mirage"),
        )

    def test_import_yt_dlp_and_bilibili_vlist_and_merge(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            tmp_dir = Path(tmp)
            yt_dlp_file = tmp_dir / "ytdlp.json"
            yt_dlp_file.write_text(
                json.dumps(
                    {
                        "entries": [
                            {
                                "id": "BV1aa411c7mD",
                                "title": "donk Mirage 30-10 POV",
                                "url": "https://www.bilibili.com/video/BV1aa411c7mD",
                                "timestamp": 1730000000,
                            },
                            {
                                "id": "BV1bb411c7mE",
                                "title": "NiKo 炼狱小镇 POV Demo",
                                "timestamp": 1730100000,
                            },
                        ]
                    },
                    ensure_ascii=False,
                ),
                encoding="utf-8",
            )
            entries = load_from_json_file(yt_dlp_file)
            self.assertEqual(len(entries), 2)
            self.assertEqual(entries[0]["player"], "donk")
            self.assertEqual(entries[0]["map"], "de_mirage")
            self.assertEqual(entries[1]["player"], "NiKo")
            self.assertEqual(entries[1]["map"], "de_inferno")

            out_catalog = tmp_dir / "pov_catalog.json"
            rc = main(["--from-json", str(yt_dlp_file), "--output", str(out_catalog)])
            self.assertEqual(rc, 0)

            bili_file = tmp_dir / "bili.json"
            bili_file.write_text(
                json.dumps(
                    {
                        "code": 0,
                        "data": {
                            "list": {
                                "vlist": [
                                    {
                                        "bvid": "BV1cc411c7mF",
                                        "title": "m0NESY Dust2 AWP POV",
                                        "created": 1730200000,
                                    }
                                ]
                            }
                        },
                    },
                    ensure_ascii=False,
                ),
                encoding="utf-8",
            )
            rc2 = main(["--from-json", str(bili_file), "--output", str(out_catalog)])
            self.assertEqual(rc2, 0)

            merged = json.loads(out_catalog.read_text(encoding="utf-8"))
            self.assertEqual(len(merged["items"]), 3)
            self.assertEqual(merged["items"][0]["bvid"], "BV1cc411c7mF")
            self.assertEqual(merged["items"][0]["map"], "de_dust2")

    def test_wbi_sign_produces_md5_and_strips_special_chars(self) -> None:
        signed = sign_wbi_params(
            {"mid": "372881010", "note": "a!b'c(d)*"},
            "7cd084941338484aae1ad9425b84077c",
            "4932caff0ff746eab6f01bf08b70ac45",
        )
        self.assertEqual(signed["note"], "abcd")
        self.assertEqual(len(signed["w_rid"]), 32)
        self.assertTrue(signed["wts"].isdigit())


if __name__ == "__main__":
    unittest.main()
