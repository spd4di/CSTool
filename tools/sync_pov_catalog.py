#!/usr/bin/env python3
"""Sync and index ALL Bilibili CS2 POV videos (e.g. LIM-CS POV UID 372881010) into pov_catalog.json."""

from __future__ import annotations

import argparse
from collections import Counter
import hashlib
import json
import os
from pathlib import Path
import re
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from typing import Any

DEFAULT_MID = "372881010"
USER_AGENT = (
    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) "
    "AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36"
)

MIXIN_KEY_ENC_TAB = [
    46, 47, 18, 2, 53, 8, 23, 32, 15, 50, 10, 31, 58, 3, 45, 35,
    27, 43, 5, 49, 33, 9, 42, 19, 29, 28, 14, 39, 12, 38, 41, 13,
    37, 48, 7, 16, 24, 55, 40, 61, 26, 17, 0, 1, 60, 51, 30, 4,
    22, 25, 54, 21, 56, 59, 6, 63, 57, 62, 11, 36, 20, 34, 44, 52,
]

MAP_ALIASES: list[tuple[str, tuple[str, ...]]] = [
    ("de_mirage", ("de_mirage", "mirage", "荒漠迷城", "迷城")),
    ("de_inferno", ("de_inferno", "inferno", "炼狱小镇", "小镇")),
    ("de_dust2", ("de_dust2", "dust2", "dust 2", "dust ii", "炙热沙城", "沙二", "沙漠二")),
    ("de_ancient", ("de_ancient", "ancient", "远古遗迹", "遗迹")),
    ("de_anubis", ("de_anubis", "anubis", "阿努比斯")),
    ("de_nuke", ("de_nuke", "nuke", "核子危机", "核子")),
    ("de_overpass", ("de_overpass", "overpass", "死亡游乐园", "游乐园")),
    ("de_vertigo", ("de_vertigo", "vertigo", "陨命大厦", "大厦")),
    ("de_train", ("de_train", "train", "列车停放站", "火车")),
]

KNOWN_PLAYERS: tuple[str, ...] = (
    # Superstars & Tier-1 Stars
    "donk", "m0NESY", "ZywOo", "NiKo", "ropz", "s1mple", "kyousuke", "sh1ro",
    "b1t", "jL", "w0nderful", "iM", "Aleksib", "broky", "frozen", "rain", "karrigan",
    "Twistzz", "EliGE", "NAF", "ultimate", "NertZ", "flameZ", "Spinx", "mezii", "apEX",
    "Jimpphat", "torzsi", "xertioN", "siuhy", "Brollan", "malbsMd", "huNter-", "Snax",
    "HeavyGod", "device", "stavn", "jabbi", "cadiaN", "blameF", "magixx", "zont1x",
    "chopper", "KSCERATO", "yuurih", "FalleN", "chelo", "skullz", "molodoy",
    # Asian / Chinese / MongolZ
    "Senzu", "910", "bLitz", "Techno4K", "Techno", "mzinho",
    "JamYoung", "Moseyuh", "Mercury", "Jee", "Attacker",
    "EmiliaQAQ", "Starry", "z4kr", "Westmelon", "kaze", "C4LLM3SU3",
    # CIS / EU / NA / SA / AU
    "XANTARES", "Wicadia", "MAJ3R", "woxic", "Calyx",
    "Maka", "bodyy", "Lucky", "Ex3rcice", "Graviti",
    "SunPayus", "TeSeS", "kyxsan", "degster", "Magisk",
    "electronic", "FL1T", "fame", "Jame", "n0rb3r7", "ICY", "mir",
    "zweih", "tN1R", "makazze", "jks", "sjuush", "syrsoN", "tabseN", "Krimbo",
    "JDC", "rigoN", "hallzerk", "JT", "Grim", "floppy",
    "YEKINDAR", "HooXi", "headtr1ck", "r1nkle", "sdy", "k0nfig",
    "dupreeh", "gla1ve", "acoR", "ztr", "sl3nd", "Tauson",
    "ins", "aliStair", "dexter", "Liazz", "Vexite",
    "biguzera", "nqz", "lux", "kauez", "snow", "insani",
    "Maluk3", "Try", "dav1deuS", "latto", "dumau",
    "Ax1Le", "nafany", "Boombl4", "interz", "KaiR0N-", "Magnojez", "nota",
    "rainwaker", "hades", "kRaSnaL", "Siuhy", "regali", "PR",
    "Swisher", "Lake", "MalbsMd", "reck", "s1n", "phzy",
    "oSee", "hexT", "autimatic", "Stewie2K", "Grim", "nicx",
)

_STOP_TOKENS = {
    # Game & video terms
    "cs2", "csgo", "pov", "demo", "pro", "faceit", "major", "iem", "blast",
    "esl", "pgl", "epl", "rmr", "fpl", "5e", "5eplay", "perfectworld", "pw",
    "vs", "on", "at", "in", "the", "of", "and", "with", "for", "from", "to",
    "lim", "lim-cs", "highlights", "highlight", "clutch", "ace", "1v1", "1v2",
    "1v3", "1v4", "1v5", "2k", "3k", "4k", "5k", "bo1", "bo3", "bo5",
    "final", "finals", "semifinal", "quarterfinal", "playoffs", "group",
    "awp", "ak", "ak47", "m4a1", "m4a4", "deagle", "usp", "glock",
    "rating", "adr", "kills", "mvp", "ct", "t", "elo", "lvl10",
    # Major team names (avoid mistaking team tags for player names)
    "spirit", "vitality", "navi", "natus", "vincere", "faze", "g2", "mouz",
    "furia", "mongolz", "astralis", "liquid", "heroic", "falcons", "aurora",
    "eternal", "fire", "ef", "tyloo", "lvg", "lynn", "vision", "ra", "rare", "atom",
    "3dmax", "big", "complexity", "col", "mibr", "pain", "virtus", "vp",
    "betboom", "bb", "gamerlegion", "gl", "ence", "nip", "fnatic", "cloud9", "c9",
    "og", "imperial", "legacy", "flyquest", "wildcard", "nrg", "m80",
    "saw", "sangal", "nemiga", "parivision", "9pandas", "monte", "apeks",
    "metizport", "sinners", "eclot", "ecstatic", "fluxo", "red", "canids", "sharks",
    # Tournament cities & events
    "katowice", "cologne", "shanghai", "austin", "copenhagen", "riyadh",
    "dallas", "chengdu", "melbourne", "lisbon", "london", "malta", "astana",
    "bucharest", "belgrade", "cluj", "stockholm", "antwerp", "rio", "paris",
    "budapest", "bounty", "spring", "fall", "winter", "summer", "world", "cup",
    "open", "closed", "qualifier", "grand", "stage", "arena", "championship",
}

_MAP_TOKENS = {
    alias.lower()
    for _, aliases in MAP_ALIASES
    for alias in aliases
}


def load_extra_players(raw_arg: str) -> list[str]:
    """Parse --extra-players from either a file path or a comma-separated string."""
    if not raw_arg.strip():
        return []
    candidate = Path(raw_arg.strip())
    if candidate.is_file():
        lines = candidate.read_text(encoding="utf-8").splitlines()
        return [ln.strip() for ln in lines if ln.strip() and not ln.strip().startswith("#")]
    return [part.strip() for part in raw_arg.split(",") if part.strip()]


def extract_map(title: str) -> str:
    """Normalize English/Chinese map names in a video title into CS2 GSI map IDs."""
    lower = title.lower()
    for map_id, aliases in MAP_ALIASES:
        for alias in aliases:
            if alias.isascii():
                if re.search(rf"(?<![a-z0-9]){re.escape(alias)}(?![a-z0-9])", lower):
                    return map_id
            elif alias in lower:
                return map_id
    return ""


def extract_player(
    title: str, map_id: str = "", extra_players: list[str] | None = None
) -> str:
    """Extract canonical pro player name from a CS2 POV title."""
    combined_players = list(extra_players or []) + list(KNOWN_PLAYERS)
    for player in sorted(combined_players, key=len, reverse=True):
        escaped = re.escape(player.lower())
        if re.search(rf"(?<![a-z0-9]){escaped}(?![a-z0-9])", title.lower()):
            return player

    cleaned = re.sub(r"[\[\]【】()（）|｜/]+", " ", title)
    tokens = re.findall(r"[A-Za-z][A-Za-z0-9_-]{1,15}", cleaned)
    for tok in tokens:
        low = tok.lower()
        if low in _STOP_TOKENS or low in _MAP_TOKENS:
            continue
        if map_id and low == map_id.removeprefix("de_"):
            continue
        if re.fullmatch(r"(?:20\d{2}|[0-9]+k)", low):
            continue
        return tok
    return ""


def parse_pov_title(
    title: str, extra_players: list[str] | None = None
) -> tuple[str, str]:
    """Return (player, normalized_map_id) parsed from a Bilibili video title."""
    map_id = extract_map(title)
    player = extract_player(title, map_id=map_id, extra_players=extra_players)
    return player, map_id


def _http_get_json(url: str, cookie: str = "") -> dict[str, Any]:
    headers = {
        "User-Agent": USER_AGENT,
        "Referer": "https://space.bilibili.com/",
        "Accept": "application/json, text/plain, */*",
    }
    if cookie:
        headers["Cookie"] = cookie
    req = urllib.request.Request(url, headers=headers)
    with urllib.request.urlopen(req, timeout=15) as resp:
        return json.loads(resp.read().decode("utf-8"))


def _get_wbi_keys(cookie: str = "") -> tuple[str, str]:
    data = _http_get_json("https://api.bilibili.com/x/web-interface/nav", cookie=cookie)
    wbi = data.get("data", {}).get("wbi_img", {})
    img_url = wbi.get("img_url", "")
    sub_url = wbi.get("sub_url", "")
    img_key = img_url.rsplit("/", 1)[-1].split(".", 1)[0]
    sub_key = sub_url.rsplit("/", 1)[-1].split(".", 1)[0]
    if not img_key or not sub_key:
        raise RuntimeError("无法获取 Bilibili WBI 签名密钥（nav 接口未返回 wbi_img）")
    return img_key, sub_key


def _mixin_key(orig: str) -> str:
    return "".join(orig[i] for i in MIXIN_KEY_ENC_TAB if i < len(orig))[:32]


def sign_wbi_params(params: dict[str, Any], img_key: str, sub_key: str) -> dict[str, str]:
    """Sign Bilibili WBI parameters with wts and w_rid."""
    mixin = _mixin_key(img_key + sub_key)
    signed: dict[str, str] = {}
    for k, v in sorted({**params, "wts": str(int(time.time()))}.items()):
        val = "".join(ch for ch in str(v) if ch not in "!'()*")
        signed[str(k)] = val
    query = urllib.parse.urlencode(signed)
    signed["w_rid"] = hashlib.md5((query + mixin).encode("utf-8")).hexdigest()
    return signed


def fetch_bilibili_space(
    mid: str, max_pages: int = 0, cookie: str = "", delay_sec: float = 1.2
) -> list[dict[str, Any]]:
    """Fetch public video list from a Bilibili UP's space via WBI search API.

    max_pages == 0 fetches all pages until the UP's entire list is retrieved.
    """
    img_key, sub_key = _get_wbi_keys(cookie=cookie)
    collected: list[dict[str, Any]] = []
    page = 1
    while max_pages <= 0 or page <= max_pages:
        try:
            params = sign_wbi_params(
                {"mid": mid, "ps": 30, "tid": 0, "pn": page, "order": "pubdate"},
                img_key,
                sub_key,
            )
            url = (
                "https://api.bilibili.com/x/space/wbi/arc/search?"
                f"{urllib.parse.urlencode(params)}"
            )
            payload = _http_get_json(url, cookie=cookie)
            code = payload.get("code", -1)
            if code != 0:
                msg = payload.get("message", "unknown error")
                raise RuntimeError(f"Bilibili API 返回错误 code={code} ({msg})")
        except (RuntimeError, urllib.error.URLError, json.JSONDecodeError) as exc:
            if collected:
                print(
                    f"[警告] 第 {page} 页抓取中断（{exc}），将先保存已获取的 {len(collected)} 部视频。",
                    file=sys.stderr,
                )
                break
            raise

        vlist = payload.get("data", {}).get("list", {}).get("vlist", [])
        if not vlist:
            break
        collected.extend(vlist)
        total = int(payload.get("data", {}).get("page", {}).get("count", 0) or 0)
        print(f"[第 {page} 页] 已获取 {len(collected)}/{total or '?'} 部视频...")
        if total and len(collected) >= total:
            break
        page += 1
        if max_pages <= 0 or page <= max_pages:
            time.sleep(delay_sec)
    return collected


def normalize_raw_entries(
    raw: Any, extra_players: list[str] | None = None
) -> list[dict[str, Any]]:
    """Normalize yt-dlp JSON, Bilibili arc/search JSON, or simple list into entry dicts."""
    if isinstance(raw, list):
        items = raw
    elif isinstance(raw, dict):
        if "entries" in raw and isinstance(raw["entries"], list):
            items = raw["entries"]
        elif "items" in raw and isinstance(raw["items"], list):
            items = raw["items"]
        elif isinstance(raw.get("data"), dict) and isinstance(
            raw["data"].get("list", {}).get("vlist"), list
        ):
            items = raw["data"]["list"]["vlist"]
        else:
            items = [raw]
    else:
        return []

    normalized: list[dict[str, Any]] = []
    for item in items:
        if not isinstance(item, dict):
            continue
        title = str(item.get("title", "")).strip()
        bvid = str(item.get("bvid") or item.get("id") or "").strip()
        url = str(item.get("url") or item.get("webpage_url") or "").strip()
        if not bvid and url:
            m = re.search(r"(BV[0-9A-Za-z]+)", url)
            if m:
                bvid = m.group(1)
        if not bvid or not title:
            continue
        if not url or not url.startswith("http"):
            url = f"https://www.bilibili.com/video/{bvid}"
        pubdate = int(
            item.get("created") or item.get("pubdate") or item.get("timestamp") or 0
        )
        player = str(item.get("player") or "").strip()
        map_id = str(item.get("map") or "").strip()
        parsed_player, parsed_map = parse_pov_title(title, extra_players=extra_players)
        normalized.append(
            {
                "bvid": bvid,
                "url": url,
                "title": title,
                "player": player or parsed_player,
                "map": map_id or parsed_map,
                "pubdate": pubdate,
            }
        )
    return normalized


def load_from_json_file(
    path: Path, extra_players: list[str] | None = None
) -> list[dict[str, Any]]:
    """Load entries from either a JSON document or newline-delimited JSON."""
    text = path.read_text(encoding="utf-8").strip()
    if not text:
        return []
    try:
        return normalize_raw_entries(json.loads(text), extra_players=extra_players)
    except json.JSONDecodeError:
        rows = [json.loads(line) for line in text.splitlines() if line.strip()]
        return normalize_raw_entries(rows, extra_players=extra_players)


def merge_catalog(
    existing_path: Path, new_items: list[dict[str, Any]], mid: str
) -> dict[str, Any]:
    """Merge new entries into an existing catalog by bvid, sorted newest first."""
    by_bvid: dict[str, dict[str, Any]] = {}
    if existing_path.exists():
        try:
            old = json.loads(existing_path.read_text(encoding="utf-8"))
            for item in old.get("items", []):
                if item.get("bvid"):
                    by_bvid[item["bvid"]] = item
        except (json.JSONDecodeError, OSError):
            pass

    for item in new_items:
        by_bvid[item["bvid"]] = item

    sorted_items = sorted(
        by_bvid.values(),
        key=lambda x: (int(x.get("pubdate", 0)), x.get("bvid", "")),
        reverse=True,
    )
    return {
        "updated_at": int(time.time()),
        "source_mid": mid,
        "items": sorted_items,
    }


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="全量抓取并索引 B站 CS2 POV UP 主（默认 UID 372881010）视频片单到 pov_catalog.json"
    )
    parser.add_argument("--mid", default=DEFAULT_MID, help="B站 UP 主 UID（默认 372881010）")
    parser.add_argument("--output", default="pov_catalog.json", help="输出 JSON 路径")
    parser.add_argument(
        "--max-pages",
        type=int,
        default=0,
        help="最多抓取页数（0 表示全量抓完该 UP 所有分页，默认 0）",
    )
    parser.add_argument(
        "--delay",
        type=float,
        default=1.2,
        help="翻页请求间隔秒数（默认 1.2 秒）",
    )
    parser.add_argument(
        "--cookie",
        default=os.environ.get("BILIBILI_COOKIE", ""),
        help="可选 B站 Cookie 字符串（也可通过环境变量 BILIBILI_COOKIE 传入）",
    )
    parser.add_argument(
        "--extra-players",
        default="",
        help="追加自定义选手名（逗号分隔如 'JamYoung,Starry'，或指定每行一个名字的 txt 文件）",
    )
    parser.add_argument(
        "--from-json",
        default=None,
        help="从本地 JSON 导入（如 yt-dlp --flat-playlist -J 导出的文件）",
    )
    parser.add_argument(
        "--no-merge",
        action="store_true",
        help="不与现有输出文件合并，直接覆盖",
    )
    args = parser.parse_args(argv)

    extra_players = load_extra_players(args.extra_players)
    out_path = Path(args.output)
    try:
        if args.from_json:
            new_items = load_from_json_file(
                Path(args.from_json), extra_players=extra_players
            )
        else:
            raw_vlist = fetch_bilibili_space(
                args.mid,
                max_pages=args.max_pages,
                cookie=args.cookie,
                delay_sec=args.delay,
            )
            new_items = normalize_raw_entries(raw_vlist, extra_players=extra_players)
    except urllib.error.HTTPError as exc:
        print(
            f"[错误] HTTP {exc.code}: {exc.reason}\n"
            "提示：B站风控拦截时，请改用：\n"
            "  1) 传入浏览器 Cookie：--cookie 'SESSDATA=...; buvid3=...'\n"
            "  2) 或用 yt-dlp 导出后导入：\n"
            f"     yt-dlp --cookies-from-browser edge --flat-playlist -J https://space.bilibili.com/{args.mid}/video > videos.json\n"
            "     python3 tools/sync_pov_catalog.py --from-json videos.json",
            file=sys.stderr,
        )
        return 1
    except (RuntimeError, urllib.error.URLError, OSError, json.JSONDecodeError) as exc:
        print(
            f"[错误] {exc}\n"
            "提示：可使用浏览器 Cookie（--cookie 'SESSDATA=...; buvid3=...'）或 yt-dlp 导出后通过 --from-json 导入。",
            file=sys.stderr,
        )
        return 1

    if args.no_merge:
        catalog = {
            "updated_at": int(time.time()),
            "source_mid": args.mid,
            "items": sorted(
                new_items,
                key=lambda x: (int(x.get("pubdate", 0)), x.get("bvid", "")),
                reverse=True,
            ),
        }
    else:
        catalog = merge_catalog(out_path, new_items, args.mid)

    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(
        json.dumps(catalog, ensure_ascii=False, indent=2) + "\n", encoding="utf-8"
    )

    items = catalog["items"]
    mapped = sum(1 for i in items if i.get("map"))
    playered = sum(1 for i in items if i.get("player"))
    top_players = Counter(i["player"] for i in items if i.get("player")).most_common(10)
    top_maps = Counter(i["map"] for i in items if i.get("map")).most_common(10)
    print(
        f"已写入 {out_path}：共 {len(items)} 部视频"
        f"（识别地图 {mapped} 部，识别选手 {playered} 部）"
    )
    if top_players:
        print(
            "热门选手 Top 10: "
            + ", ".join(f"{name}({cnt})" for name, cnt in top_players)
        )
    if top_maps:
        print(
            "地图分布: "
            + ", ".join(f"{name}({cnt})" for name, cnt in top_maps)
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
