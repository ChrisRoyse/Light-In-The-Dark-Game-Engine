#!/usr/bin/env python3
"""Seed the external Light in the Dark CC0 asset vault.

This tool intentionally stores large binary assets outside the git repository.
It only downloads from source/license pairs that are explicitly allowlisted in
this file, writes a JSONL manifest for every downloaded file, verifies hashes,
and fails on corrupt or ambiguous existing state.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import dataclasses
import datetime as dt
import html as html_lib
import hashlib
import json
import logging
import os
import posixpath
import re
import shutil
import sys
import time
import urllib.parse
import urllib.request
import urllib.error
import zipfile
from pathlib import Path
from typing import Any

from quaternius_discovery import (
    QUATERNIUS_BASE_URL,
    drive_folder_ids,
    has_license_marker,
    html_text,
    pack_page_urls,
    pack_slug,
    pack_tags,
    pack_title,
)


BYTES_PER_GB = 1024**3
REPO_ROOT = Path(__file__).resolve().parents[2]
POLYHAVEN_API = "https://api.polyhaven.com"
AMBIENTCG_API = "https://ambientCG.com/api/v3/assets"
DEFAULT_VAULT_ROOT = REPO_ROOT / "local-asset-vault"
DEFAULT_USER_AGENT = (
    "LitDGameEditorAssetIntake/0.1 "
    "(https://github.com/Light-in-the-Dark-Analytics/light-in-the-dark-game-engine/issues/1242)"
)

KENNEY_PACK_SLUGS = (
    "fantasy-town-kit",
    "castle-kit",
    "modular-dungeon-kit",
    "mini-dungeon",
    "tiny-dungeon",
    "isometric-miniature-dungeon",
    "roguelike-caves-dungeons",
    "medieval-rts",
    "platformer-pack-medieval",
    "retro-fantasy-kit",
    "tower-defense-kit",
)

KAYKIT_OWNER = "KayKit-Game-Assets"
KAYKIT_REPO_ALLOWLIST = (
    "KayKit-Dungeon-Remastered-1.0",
    "KayKit-Medieval-Hexagon-Pack-1.0",
    "KayKit-Character-Pack-Adventures-1.0",
    "KayKit-Character-Pack-Skeletons-1.0",
    "KayKit-City-Builder-Bits-1.0",
    "KayKit-Furniture-Bits-1.0",
    "KayKit-Halloween-Bits-1.0",
    "KayKit-Prototype-Bits-1.0",
    "KayKit-Restaurant-Bits-1.0",
    "KayKit-Space-Base-Bits-1.0",
)

ASSET_TYPE_PRIORITY = {
    "game-kit": 1000,
    "model": 350,
    "terrain": 300,
    "surface": 180,
    "material": 160,
    "hdri": 120,
}

VISUAL_TARGET_KEYWORDS = {
    "abandoned": 4,
    "ancient": 3,
    "barrel": 2,
    "brick": 5,
    "building": 4,
    "castle": 6,
    "cave": 4,
    "church": 5,
    "cliff": 5,
    "cobble": 6,
    "cobblestone": 6,
    "container": 2,
    "crate": 2,
    "dirt": 4,
    "dungeon": 6,
    "forest": 4,
    "gothic": 5,
    "grave": 5,
    "graveyard": 6,
    "ground": 4,
    "historic": 3,
    "lava": 5,
    "medieval": 7,
    "moss": 4,
    "mountain": 4,
    "old": 2,
    "path": 4,
    "paving": 6,
    "rock": 6,
    "rocks": 6,
    "ruin": 7,
    "ruins": 7,
    "rustic": 4,
    "snow": 3,
    "soil": 3,
    "statue": 3,
    "stone": 7,
    "stump": 3,
    "terrain": 7,
    "tile": 4,
    "tiles": 4,
    "tomb": 5,
    "tree": 3,
    "urban": 2,
    "wall": 5,
    "wood": 4,
    "woodland": 4,
}


@dataclasses.dataclass(frozen=True)
class SourcePolicy:
    source: str
    license_name: str
    license_url: str
    api_url: str


POLICIES = {
    "polyhaven": SourcePolicy(
        source="polyhaven",
        license_name="CC0-1.0",
        license_url="https://polyhaven.com/license",
        api_url="https://polyhaven.com/our-api",
    ),
    "ambientcg": SourcePolicy(
        source="ambientcg",
        license_name="CC0-1.0",
        license_url="https://docs.ambientcg.com/license/",
        api_url="https://docs.ambientcg.com/api/v3/assets/",
    ),
    "kenney": SourcePolicy(
        source="kenney",
        license_name="CC0-1.0",
        license_url="https://www.kenney.nl/support",
        api_url="https://www.kenney.nl/assets",
    ),
    "kaykit": SourcePolicy(
        source="kaykit",
        license_name="CC0-1.0",
        license_url="https://github.com/KayKit-Game-Assets",
        api_url="https://api.github.com/users/KayKit-Game-Assets/repos",
    ),
    "quaternius": SourcePolicy(
        source="quaternius",
        license_name="CC0-1.0",
        license_url="https://quaternius.com/",
        api_url="https://drive.google.com/drive/folders/",
    ),
}


@dataclasses.dataclass(frozen=True)
class DownloadItem:
    source: str
    asset_id: str
    asset_type: str
    title: str
    source_url: str
    license_name: str
    license_url: str
    api_url: str
    url: str
    destination: Path
    declared_size: int
    md5: str | None
    bundle_key: str
    extraction_key: str | None = None


@dataclasses.dataclass(frozen=True)
class Candidate:
    source: str
    asset_id: str
    asset_type: str
    title: str
    source_url: str
    license_name: str
    license_url: str
    score: int
    tags: tuple[str, ...]
    items: tuple[DownloadItem, ...]
    rejected_reason: str | None = None


@dataclasses.dataclass(frozen=True)
class DownloadResult:
    item: DownloadItem
    status: str
    bytes_on_disk: int
    sha256: str
    md5_actual: str | None


@dataclasses.dataclass(frozen=True)
class DriveEntry:
    file_id: str
    name: str
    kind: str


@dataclasses.dataclass(frozen=True)
class DriveFile:
    file_id: str
    name: str
    path_parts: tuple[str, ...]
    url: str
    declared_size: int
    content_type: str


def utc_now_iso() -> str:
    return dt.datetime.now(dt.timezone.utc).isoformat(timespec="seconds")


def setup_logging(vault_root: Path) -> Path:
    logs_dir = vault_root / "logs"
    logs_dir.mkdir(parents=True, exist_ok=True)
    log_path = logs_dir / f"asset_intake_{dt.datetime.now().strftime('%Y%m%d_%H%M%S')}.log"
    logging.basicConfig(
        level=logging.INFO,
        format="%(asctime)s %(levelname)s %(message)s",
        handlers=[
            logging.StreamHandler(sys.stdout),
            logging.FileHandler(log_path, encoding="utf-8"),
        ],
    )
    return log_path


def sanitize_component(value: str) -> str:
    safe = re.sub(r"[^A-Za-z0-9._-]+", "_", value.strip())
    safe = safe.strip("._")
    if not safe:
        raise ValueError(f"Cannot make a safe path component from {value!r}")
    return safe


def safe_rel_path(raw: str) -> Path:
    parts = [sanitize_component(part) for part in raw.replace("\\", "/").split("/") if part]
    if not parts:
        raise ValueError(f"Empty relative path from {raw!r}")
    return Path(*parts)


def filename_from_url(url: str) -> str:
    parsed = urllib.parse.urlparse(url)
    name = posixpath.basename(urllib.parse.unquote(parsed.path))
    if name.lower() == "get":
        query = urllib.parse.parse_qs(parsed.query)
        requested_file = query.get("file", [None])[0]
        if requested_file:
            name = requested_file
    return sanitize_component(name)


def fetch_json(url: str, user_agent: str, timeout: int = 60) -> Any:
    request = urllib.request.Request(url, headers={"User-Agent": user_agent})
    with urllib.request.urlopen(request, timeout=timeout) as response:
        data = response.read()
    return json.loads(data.decode("utf-8"))


def fetch_text(url: str, user_agent: str, timeout: int = 60) -> str:
    request = urllib.request.Request(url, headers={"User-Agent": user_agent})
    with urllib.request.urlopen(request, timeout=timeout) as response:
        data = response.read()
    return data.decode("utf-8", errors="replace")


class NoRedirectHandler(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):  # type: ignore[no-untyped-def]
        return None


def encode_url_path(url: str) -> str:
    parts = urllib.parse.urlsplit(url)
    path = urllib.parse.quote(urllib.parse.unquote(parts.path), safe="/%")
    query = urllib.parse.quote(urllib.parse.unquote(parts.query), safe="=&%")
    return urllib.parse.urlunsplit((parts.scheme, parts.netloc, path, query, parts.fragment))


def resolve_single_redirect(url: str, user_agent: str, timeout: int = 60) -> str:
    opener = urllib.request.build_opener(NoRedirectHandler)
    request = urllib.request.Request(url, headers={"User-Agent": user_agent})
    try:
        with opener.open(request, timeout=timeout):
            return url
    except urllib.error.HTTPError as exc:
        if 300 <= exc.code < 400:
            location = exc.headers.get("Location")
            if not location:
                raise ValueError(f"Redirect without Location for {url}") from exc
            redirected = urllib.parse.urljoin(url, location)
            return encode_url_path(redirected)
        raise


def declared_content_length(url: str, user_agent: str, timeout: int = 60) -> int:
    request = urllib.request.Request(url, headers={"User-Agent": user_agent}, method="HEAD")
    with urllib.request.urlopen(request, timeout=timeout) as response:
        value = response.headers.get("Content-Length")
    if value is None:
        raise ValueError(f"Server did not provide Content-Length for {url}")
    length = int(value)
    if length <= 0:
        raise ValueError(f"Server returned non-positive Content-Length for {url}: {value}")
    return length


def response_header_filename(disposition: str) -> str | None:
    if not disposition:
        return None
    encoded = re.search(r"filename\*=UTF-8''([^;]+)", disposition, flags=re.IGNORECASE)
    if encoded:
        return sanitize_component(urllib.parse.unquote(encoded.group(1).strip().strip('"')))
    plain = re.search(r'filename="?([^";]+)"?', disposition, flags=re.IGNORECASE)
    if plain:
        return sanitize_component(urllib.parse.unquote(plain.group(1).strip()))
    return None


def google_drive_download_url(file_id: str) -> str:
    return f"https://drive.google.com/uc?export=download&id={urllib.parse.quote(file_id, safe='')}"


def google_drive_folder_url(folder_id: str) -> str:
    return f"https://drive.google.com/drive/folders/{urllib.parse.quote(folder_id, safe='')}?usp=sharing"


def google_drive_file_metadata(file_id: str, fallback_name: str, user_agent: str, timeout: int = 60) -> DriveFile:
    url = google_drive_download_url(file_id)
    request = urllib.request.Request(url, headers={"User-Agent": user_agent}, method="HEAD")
    with urllib.request.urlopen(request, timeout=timeout) as response:
        disposition = response.headers.get("Content-Disposition", "")
        content_type = response.headers.get("Content-Type", "")
        value = response.headers.get("Content-Length")
    if "attachment" not in disposition.lower():
        raise ValueError(f"Google Drive file {file_id} did not return an attachment response")
    if "text/html" in content_type.lower():
        raise ValueError(f"Google Drive file {file_id} returned HTML instead of asset bytes")
    if value is None:
        raise ValueError(f"Google Drive file {file_id} did not return Content-Length")
    declared_size = int(value)
    if declared_size <= 0:
        raise ValueError(f"Google Drive file {file_id} returned non-positive Content-Length: {value}")
    name = response_header_filename(disposition) or sanitize_component(fallback_name)
    return DriveFile(
        file_id=file_id,
        name=name,
        path_parts=(name,),
        url=url,
        declared_size=declared_size,
        content_type=content_type,
    )


def google_drive_entry_from_tooltip(file_id: str, tooltip: str) -> DriveEntry | None:
    tooltip = html_lib.unescape(tooltip).strip()
    suffixes = (
        (" Compressed Archive", "file"),
        (" Shared folder", "folder"),
        (" Binary", "file"),
        (" Image", "file"),
        (" Text", "file"),
        (" PDF", "file"),
        (" Video", "file"),
        (" Audio", "file"),
        (" Archive", "file"),
    )
    for suffix, kind in suffixes:
        if tooltip.endswith(suffix):
            name = tooltip[: -len(suffix)].strip()
            if name:
                return DriveEntry(file_id=file_id, name=name, kind=kind)
    return None


def parse_google_drive_entries(html_text: str) -> list[DriveEntry]:
    entries: list[DriveEntry] = []
    seen: set[str] = set()
    pattern = re.compile(r'data-id="([A-Za-z0-9_-]{20,})"[^>]*data-tooltip="([^"]+)"')
    for match in pattern.finditer(html_text):
        file_id = match.group(1)
        if file_id in seen:
            continue
        entry = google_drive_entry_from_tooltip(file_id, match.group(2))
        if entry is None:
            continue
        entries.append(entry)
        seen.add(file_id)
    return sorted(entries, key=lambda entry: (entry.kind != "folder", entry.name.lower(), entry.file_id))


def collect_google_drive_files(
    *,
    folder_id: str,
    user_agent: str,
    path_parts: tuple[str, ...] = (),
    depth: int = 0,
    max_depth: int = 4,
    metadata_workers: int = 8,
) -> list[DriveFile]:
    if depth > max_depth:
        raise RuntimeError(f"Google Drive recursion exceeded max depth {max_depth} at folder {folder_id}")
    folder_url = google_drive_folder_url(folder_id)
    html_text = fetch_text(folder_url, user_agent)
    entries = parse_google_drive_entries(html_text)
    if not entries:
        raise RuntimeError(f"No Google Drive entries found in {folder_url}")
    files: list[DriveFile] = []
    file_entries: list[tuple[DriveEntry, tuple[str, ...]]] = []
    for entry in entries:
        safe_name = sanitize_component(entry.name)
        if entry.kind == "folder":
            files.extend(
                collect_google_drive_files(
                    folder_id=entry.file_id,
                    user_agent=user_agent,
                    path_parts=path_parts + (safe_name,),
                    depth=depth + 1,
                    max_depth=max_depth,
                    metadata_workers=metadata_workers,
                )
            )
            continue
        file_entries.append((entry, path_parts))

    def metadata_for_entry(entry_with_path: tuple[DriveEntry, tuple[str, ...]]) -> DriveFile:
        entry, parent_parts = entry_with_path
        metadata = google_drive_file_metadata(entry.file_id, entry.name, user_agent)
        return DriveFile(
            file_id=metadata.file_id,
            name=metadata.name,
            path_parts=parent_parts + (metadata.name,),
            url=metadata.url,
            declared_size=metadata.declared_size,
            content_type=metadata.content_type,
        )

    if file_entries:
        workers = max(1, min(metadata_workers, len(file_entries)))
        with concurrent.futures.ThreadPoolExecutor(max_workers=workers) as executor:
            for drive_file in executor.map(metadata_for_entry, file_entries):
                files.append(drive_file)
    return sorted(files, key=lambda drive_file: "/".join(drive_file.path_parts).lower())


def score_asset(asset_id: str, metadata: dict[str, Any]) -> int:
    fields: list[str] = [asset_id, str(metadata.get("name", "")), str(metadata.get("title", ""))]
    for key in ("description", "shortDescription", "longDescription"):
        value = metadata.get(key)
        if value:
            fields.append(str(value))
    for key in ("tags", "categories"):
        value = metadata.get(key) or []
        if isinstance(value, list):
            fields.extend(str(entry) for entry in value)
    haystack = " ".join(fields).lower().replace("_", " ").replace("-", " ")
    score = 0
    for keyword, weight in VISUAL_TARGET_KEYWORDS.items():
        if re.search(rf"\b{re.escape(keyword)}\b", haystack):
            score += weight
    if "collection: the_shed" in haystack:
        score += 1
    return score


def source_policy(name: str) -> SourcePolicy:
    try:
        return POLICIES[name]
    except KeyError as exc:
        raise ValueError(f"Unsupported source {name!r}; allowed sources: {sorted(POLICIES)}") from exc


def exact_poly_file(files: dict[str, Any], top_key: str, resolution: str, extension: str) -> dict[str, Any]:
    try:
        entry = files[top_key][resolution][extension]
    except KeyError as exc:
        raise KeyError(f"missing Poly Haven {top_key}/{resolution}/{extension}") from exc
    required = {"url", "size", "md5"}
    if not required.issubset(entry):
        missing = sorted(required - set(entry))
        raise KeyError(f"missing Poly Haven file fields: {missing}")
    return entry


def poly_items_for_file(
    *,
    policy: SourcePolicy,
    asset_id: str,
    title: str,
    asset_type: str,
    source_url: str,
    root_parts: tuple[str, ...],
    bundle_key: str,
    file_entry: dict[str, Any],
) -> tuple[DownloadItem, ...]:
    items: list[DownloadItem] = []
    main_name = filename_from_url(file_entry["url"])
    main_dest = Path("sources", "polyhaven", *root_parts, main_name)
    items.append(
        DownloadItem(
            source=policy.source,
            asset_id=asset_id,
            asset_type=asset_type,
            title=title,
            source_url=source_url,
            license_name=policy.license_name,
            license_url=policy.license_url,
            api_url=policy.api_url,
            url=file_entry["url"],
            destination=main_dest,
            declared_size=int(file_entry["size"]),
            md5=str(file_entry["md5"]),
            bundle_key=bundle_key,
        )
    )
    include = file_entry.get("include") or {}
    if not isinstance(include, dict):
        raise ValueError(f"Poly Haven include field is not an object for {asset_id}")
    for include_rel, include_entry in include.items():
        required = {"url", "size", "md5"}
        if not required.issubset(include_entry):
            missing = sorted(required - set(include_entry))
            raise KeyError(f"missing Poly Haven include fields for {asset_id}: {missing}")
        rel = safe_rel_path(str(include_rel))
        items.append(
            DownloadItem(
                source=policy.source,
                asset_id=asset_id,
                asset_type=asset_type,
                title=title,
                source_url=source_url,
                license_name=policy.license_name,
                license_url=policy.license_url,
                api_url=policy.api_url,
                url=include_entry["url"],
                destination=Path("sources", "polyhaven", *root_parts, rel),
                declared_size=int(include_entry["size"]),
                md5=str(include_entry["md5"]),
                bundle_key=bundle_key,
            )
        )
    return tuple(items)


def polyhaven_candidates(args: argparse.Namespace, user_agent: str) -> tuple[list[Candidate], list[dict[str, Any]]]:
    policy = source_policy("polyhaven")
    candidates: list[Candidate] = []
    rejections: list[dict[str, Any]] = []
    fetch_specs = [
        ("models", "model", args.poly_model_limit, args.poly_model_resolution, "gltf", "gltf"),
        ("textures", "surface", args.poly_texture_limit, args.poly_surface_resolution, "gltf", "gltf"),
        ("hdris", "hdri", args.poly_hdri_limit, args.poly_hdri_resolution, "hdri", "hdr"),
    ]
    for api_type, asset_type, limit, resolution, top_key, extension in fetch_specs:
        assets_url = f"{POLYHAVEN_API}/assets?{urllib.parse.urlencode({'t': api_type})}"
        assets = fetch_json(assets_url, user_agent)
        if not isinstance(assets, dict):
            raise ValueError(f"Poly Haven {api_type} asset list was not an object")
        ranked = sorted(
            assets.items(),
            key=lambda pair: (score_asset(pair[0], pair[1]), int(pair[1].get("download_count", 0))),
            reverse=True,
        )
        selected = [pair for pair in ranked if score_asset(pair[0], pair[1]) > 0][:limit]
        logging.info("polyhaven %s selected %s of %s assets", api_type, len(selected), len(assets))
        for asset_id, metadata in selected:
            title = str(metadata.get("name") or asset_id)
            source_url = f"https://polyhaven.com/a/{asset_id}"
            score = score_asset(asset_id, metadata)
            tags = tuple(str(tag) for tag in metadata.get("tags") or [])
            try:
                files = fetch_json(f"{POLYHAVEN_API}/files/{urllib.parse.quote(asset_id)}", user_agent)
                file_entry = exact_poly_file(files, top_key, resolution, extension)
                root_parts = (asset_type + "s", sanitize_component(asset_id), sanitize_component(resolution))
                bundle_key = f"polyhaven:{asset_type}:{asset_id}:{resolution}:{extension}"
                items = poly_items_for_file(
                    policy=policy,
                    asset_id=asset_id,
                    title=title,
                    asset_type=asset_type,
                    source_url=source_url,
                    root_parts=root_parts,
                    bundle_key=bundle_key,
                    file_entry=file_entry,
                )
                candidates.append(
                    Candidate(
                        source=policy.source,
                        asset_id=asset_id,
                        asset_type=asset_type,
                        title=title,
                        source_url=source_url,
                        license_name=policy.license_name,
                        license_url=policy.license_url,
                        score=score,
                        tags=tags,
                        items=items,
                    )
                )
            except Exception as exc:
                rejections.append(
                    {
                        "source": policy.source,
                        "asset_id": asset_id,
                        "asset_type": asset_type,
                        "title": title,
                        "reason": str(exc),
                        "requested_profile": f"{top_key}/{resolution}/{extension}",
                    }
                )
    return candidates, rejections


def ambient_fetch_assets(params: dict[str, str], user_agent: str) -> list[dict[str, Any]]:
    query = urllib.parse.urlencode(params)
    response = fetch_json(f"{AMBIENTCG_API}?{query}", user_agent)
    assets = response.get("assets")
    if not isinstance(assets, list):
        raise ValueError("ambientCG response did not contain an assets array")
    return assets


def exact_ambient_download(asset: dict[str, Any], attributes: str, extension: str) -> dict[str, Any]:
    for entry in asset.get("downloads") or []:
        if entry.get("attributes") == attributes and entry.get("extension") == extension:
            required = {"url", "size", "attributes", "extension"}
            if not required.issubset(entry):
                missing = sorted(required - set(entry))
                raise KeyError(f"missing ambientCG download fields: {missing}")
            return entry
    raise KeyError(f"missing ambientCG download {attributes}.{extension}")


def ambient_candidate_from_asset(
    *,
    policy: SourcePolicy,
    asset: dict[str, Any],
    asset_type: str,
    requested_downloads: tuple[tuple[str, str], ...],
    user_agent: str,
) -> Candidate:
    asset_id = str(asset["id"])
    title = str(asset.get("title") or asset_id)
    source_url = str(asset.get("url") or f"https://ambientcg.com/a/{asset_id}")
    score = score_asset(asset_id, asset)
    tags = tuple(str(tag) for tag in asset.get("tags") or [])
    items: list[DownloadItem] = []
    for attributes, extension in requested_downloads:
        entry = exact_ambient_download(asset, attributes, extension)
        download_url = resolve_single_redirect(entry["url"], user_agent)
        filename = filename_from_url(entry["url"])
        root_parts = (
            "sources",
            "ambientcg",
            sanitize_component(asset_type),
            sanitize_component(asset_id),
            sanitize_component(attributes),
        )
        bundle_key = f"ambientcg:{asset_type}:{asset_id}:{attributes}:{extension}"
        extraction_key = None
        if extension.lower() == "zip":
            extraction_key = str(Path("extracted", "ambientcg", asset_type, asset_id, attributes))
        items.append(
            DownloadItem(
                source=policy.source,
                asset_id=asset_id,
                asset_type=asset_type,
                title=title,
                source_url=source_url,
                license_name=policy.license_name,
                license_url=policy.license_url,
                api_url=policy.api_url,
                url=download_url,
                destination=Path(*root_parts, filename),
                declared_size=int(entry["size"]),
                md5=None,
                bundle_key=bundle_key,
                extraction_key=extraction_key,
            )
        )
    return Candidate(
        source=policy.source,
        asset_id=asset_id,
        asset_type=asset_type,
        title=title,
        source_url=source_url,
        license_name=policy.license_name,
        license_url=policy.license_url,
        score=score,
        tags=tags,
        items=tuple(items),
    )


def ambientcg_candidates(args: argparse.Namespace, user_agent: str) -> tuple[list[Candidate], list[dict[str, Any]]]:
    policy = source_policy("ambientcg")
    candidates: list[Candidate] = []
    rejections: list[dict[str, Any]] = []
    include = "downloads,tags,type,title,url"
    specs: list[tuple[str, str, int, tuple[tuple[str, str], ...], int]] = [
        (
            "material",
            "material",
            args.ambient_material_limit,
            ((args.ambient_material_resolution, "zip"),),
            2,
        ),
        (
            "hdri",
            "hdri",
            args.ambient_hdri_limit,
            ((args.ambient_hdri_resolution, "zip"),),
            1,
        ),
        (
            "3d-model",
            "model",
            args.ambient_model_limit,
            ((args.ambient_model_resolution, "zip"),),
            1,
        ),
    ]
    terrain_downloads: list[tuple[str, str]] = [(args.ambient_terrain_resolution, "zip")]
    if args.include_ambient_terrain_obj:
        terrain_downloads.append((args.ambient_terrain_obj_resolution, "obj"))
    specs.append(("terrain", "terrain", args.ambient_terrain_limit, tuple(terrain_downloads), 1))

    for query_type, asset_type, limit, downloads, min_score in specs:
        params = {
            "type": query_type,
            "sort": "popular",
            "limit": "500",
            "include": include,
        }
        if query_type == "material":
            params["category"] = "Rocks,Ground,PavingStones,Bricks,Concrete,Wood,Tiles"
        assets = ambient_fetch_assets(params, user_agent)
        ranked = sorted(
            assets,
            key=lambda asset: (score_asset(str(asset.get("id", "")), asset), str(asset.get("id", ""))),
            reverse=True,
        )
        selected = [asset for asset in ranked if score_asset(str(asset.get("id", "")), asset) >= min_score][:limit]
        logging.info("ambientcg %s selected %s of %s assets", asset_type, len(selected), len(assets))
        for asset in selected:
            asset_id = str(asset.get("id", ""))
            try:
                candidates.append(
                    ambient_candidate_from_asset(
                        policy=policy,
                        asset=asset,
                        asset_type=asset_type,
                        requested_downloads=downloads,
                        user_agent=user_agent,
                    )
                )
            except Exception as exc:
                rejections.append(
                    {
                        "source": policy.source,
                        "asset_id": asset_id,
                        "asset_type": asset_type,
                        "title": asset.get("title") or asset_id,
                        "reason": str(exc),
                        "requested_profile": ",".join(f"{a}.{e}" for a, e in downloads),
                    }
                )
    return candidates, rejections


def first_zip_link_from_html(page_url: str, html: str) -> str:
    links = re.findall(r"""href=["']([^"']+\.zip(?:\?[^"']*)?)["']""", html, flags=re.IGNORECASE)
    if not links:
        raise KeyError(f"no direct zip link found on {page_url}")
    return urllib.parse.urljoin(page_url, links[0].replace("&amp;", "&"))


def title_from_html(fallback: str, html: str) -> str:
    h1_match = re.search(r"<h1[^>]*>(.*?)</h1>", html, flags=re.IGNORECASE | re.DOTALL)
    if h1_match:
        title = re.sub(r"<[^>]+>", "", h1_match.group(1))
        title = re.sub(r"\s+", " ", title).strip()
        if title:
            return title
    return fallback.replace("-", " ").title()


def kenney_candidates(args: argparse.Namespace, user_agent: str) -> tuple[list[Candidate], list[dict[str, Any]]]:
    policy = source_policy("kenney")
    candidates: list[Candidate] = []
    rejections: list[dict[str, Any]] = []
    for slug in KENNEY_PACK_SLUGS[: args.kenney_pack_limit]:
        page_url = f"https://www.kenney.nl/assets/{slug}"
        try:
            html = fetch_text(page_url, user_agent)
            if "Creative Commons CC0" not in html:
                raise ValueError("official pack page did not contain Creative Commons CC0 marker")
            title = title_from_html(slug, html)
            zip_url = first_zip_link_from_html(page_url, html)
            filename = filename_from_url(zip_url)
            declared_size = declared_content_length(zip_url, user_agent)
            metadata = {
                "title": title,
                "tags": slug.split("-") + ["game", "kit", "3d"],
                "description": f"Kenney CC0 game-ready pack {title}",
            }
            score = score_asset(slug, metadata) + 10
            bundle_key = f"kenney:game-kit:{slug}:{filename}"
            item = DownloadItem(
                source=policy.source,
                asset_id=slug,
                asset_type="game-kit",
                title=title,
                source_url=page_url,
                license_name=policy.license_name,
                license_url=policy.license_url,
                api_url=policy.api_url,
                url=zip_url,
                destination=Path("sources", "kenney", "game-kit", sanitize_component(slug), filename),
                declared_size=declared_size,
                md5=None,
                bundle_key=bundle_key,
                extraction_key=str(Path("extracted", "kenney", "game-kit", slug)),
            )
            candidates.append(
                Candidate(
                    source=policy.source,
                    asset_id=slug,
                    asset_type="game-kit",
                    title=title,
                    source_url=page_url,
                    license_name=policy.license_name,
                    license_url=policy.license_url,
                    score=score,
                    tags=tuple(str(tag) for tag in metadata["tags"]),
                    items=(item,),
                )
            )
        except Exception as exc:
            rejections.append(
                {
                    "source": policy.source,
                    "asset_id": slug,
                    "asset_type": "game-kit",
                    "title": slug,
                    "reason": str(exc),
                    "requested_profile": "official page CC0 marker + direct zip + Content-Length",
                }
            )
    logging.info("kenney game-kit selected %s of %s configured packs", len(candidates), len(KENNEY_PACK_SLUGS))
    return candidates, rejections


def github_raw_url(owner: str, repo_name: str, branch: str, path: str) -> str:
    encoded_path = urllib.parse.quote(path, safe="/")
    return f"https://raw.githubusercontent.com/{owner}/{repo_name}/{branch}/{encoded_path}"


def kaykit_candidates(args: argparse.Namespace, user_agent: str) -> tuple[list[Candidate], list[dict[str, Any]]]:
    policy = source_policy("kaykit")
    candidates: list[Candidate] = []
    rejections: list[dict[str, Any]] = []
    repos_url = f"https://api.github.com/users/{KAYKIT_OWNER}/repos?per_page=100"
    repo_entries = fetch_json(repos_url, user_agent)
    repo_by_name = {entry["name"]: entry for entry in repo_entries}
    selected_repos = KAYKIT_REPO_ALLOWLIST[: args.kaykit_repo_limit]
    for repo_name in selected_repos:
        try:
            repo = repo_by_name[repo_name]
            branch = str(repo.get("default_branch") or "")
            if branch != "main":
                raise ValueError(f"expected default branch main, got {branch!r}")
            html_url = str(repo["html_url"])
            license_url = f"{html_url}/blob/{branch}/LICENSE.txt"
            raw_license_url = github_raw_url(KAYKIT_OWNER, repo_name, branch, "LICENSE.txt")
            license_text = fetch_text(raw_license_url, user_agent)
            if "CC0 1.0 Universal" not in license_text and "Creative Commons Zero" not in license_text:
                raise ValueError("LICENSE.txt did not contain CC0 1.0 Universal marker")
            readme_text = fetch_text(github_raw_url(KAYKIT_OWNER, repo_name, branch, "README.md"), user_agent)
            if "CC0" not in readme_text:
                raise ValueError("README.md did not contain CC0 marker")
            tree_url = f"https://api.github.com/repos/{KAYKIT_OWNER}/{repo_name}/git/trees/{branch}?recursive=1"
            tree = fetch_json(tree_url, user_agent)
            if tree.get("truncated"):
                raise RuntimeError(f"GitHub tree was truncated for {repo_name}")
            items: list[DownloadItem] = []
            seen_destinations: set[str] = set()
            for blob in sorted(tree.get("tree", []), key=lambda entry: str(entry.get("path", "")).lower()):
                if blob.get("type") != "blob":
                    continue
                path = str(blob.get("path") or "")
                size = int(blob.get("size") or 0)
                if size <= 0:
                    rejections.append(
                        {
                            "source": policy.source,
                            "asset_id": repo_name,
                            "asset_type": "game-kit",
                            "title": repo_name,
                            "reason": f"skipped zero-byte GitHub blob {path}",
                            "requested_profile": "GitHub tree blob with positive size",
                        }
                    )
                    continue
                relative_path = safe_rel_path(path)
                destination = Path("sources", "kaykit", "game-kit", sanitize_component(repo_name), relative_path)
                destination_key = destination.as_posix().lower()
                if destination_key in seen_destinations:
                    raise RuntimeError(f"Sanitized path collision in {repo_name}: {path}")
                seen_destinations.add(destination_key)
                items.append(
                    DownloadItem(
                        source=policy.source,
                        asset_id=repo_name,
                        asset_type="game-kit",
                        title=str(repo.get("description") or repo_name),
                        source_url=html_url,
                        license_name=policy.license_name,
                        license_url=license_url,
                        api_url=tree_url,
                        url=github_raw_url(KAYKIT_OWNER, repo_name, branch, path),
                        destination=destination,
                        declared_size=size,
                        md5=None,
                        bundle_key=f"kaykit:game-kit:{repo_name}:{path}",
                    )
                )
            if not items:
                raise RuntimeError(f"No downloadable blobs found for {repo_name}")
            metadata = {
                "title": repo_name,
                "description": repo.get("description") or "",
                "tags": re.split(r"[-_.\s]+", repo_name) + ["kaykit", "game", "kit", "3d"],
            }
            candidates.append(
                Candidate(
                    source=policy.source,
                    asset_id=repo_name,
                    asset_type="game-kit",
                    title=str(repo.get("description") or repo_name),
                    source_url=html_url,
                    license_name=policy.license_name,
                    license_url=license_url,
                    score=score_asset(repo_name, metadata) + 20,
                    tags=tuple(str(tag) for tag in metadata["tags"] if str(tag)),
                    items=tuple(items),
                )
            )
        except Exception as exc:
            rejections.append(
                {
                    "source": policy.source,
                    "asset_id": repo_name,
                    "asset_type": "game-kit",
                    "title": repo_name,
                    "reason": str(exc),
                    "requested_profile": "official GitHub repo + README CC0 marker + LICENSE.txt CC0 marker + untruncated tree",
                }
            )
    logging.info("kaykit game-kit selected %s of %s configured repos", len(candidates), len(selected_repos))
    return candidates, rejections


def discover_quaternius_drive_packs(user_agent: str) -> tuple[list[dict[str, Any]], list[dict[str, Any]]]:
    policy = source_policy("quaternius")
    packs: list[dict[str, Any]] = []
    rejections: list[dict[str, Any]] = []
    homepage_html = fetch_text(QUATERNIUS_BASE_URL, user_agent)
    page_urls = pack_page_urls(homepage_html)
    if not page_urls:
        raise RuntimeError(f"No official Quaternius pack pages found at {QUATERNIUS_BASE_URL}")

    seen_drive_ids: set[str] = set()
    for page_url in page_urls:
        slug = pack_slug(page_url)
        try:
            page_html = fetch_text(page_url, user_agent)
            title = pack_title(page_html, page_url)
            if not has_license_marker(page_html):
                raise ValueError("official pack page did not contain CC0 or free-commercial-use marker")
            folder_ids = drive_folder_ids(page_html)
            if not folder_ids:
                raise ValueError("official pack page did not expose a public Google Drive folder")
            if len(folder_ids) != 1:
                raise ValueError(f"official pack page exposed multiple Google Drive folders: {folder_ids}")
            drive_folder_id = folder_ids[0]
            if drive_folder_id in seen_drive_ids:
                raise ValueError(f"Google Drive folder {drive_folder_id} was already claimed by another pack")
            seen_drive_ids.add(drive_folder_id)
            packs.append(
                {
                    "slug": slug,
                    "title": title,
                    "page_url": page_url,
                    "drive_folder_id": drive_folder_id,
                    "tags": pack_tags(slug, title),
                    "description": html_text(page_html),
                }
            )
        except Exception as exc:
            rejections.append(
                {
                    "source": policy.source,
                    "asset_id": slug,
                    "asset_type": "game-kit",
                    "title": slug,
                    "reason": str(exc),
                    "requested_profile": "official Quaternius page license marker + single public Google Drive folder",
                }
            )
    logging.info("quaternius discovery accepted %s of %s official pack pages", len(packs), len(page_urls))
    return sorted(packs, key=lambda pack: str(pack["slug"])), rejections


def quaternius_candidate_from_pack(
    *,
    pack: dict[str, Any],
    policy: SourcePolicy,
    user_agent: str,
    drive_depth: int,
    metadata_workers: int,
) -> Candidate:
    slug = str(pack["slug"])
    title = str(pack["title"])
    page_url = str(pack["page_url"])
    drive_folder_id = str(pack["drive_folder_id"])
    page_html = fetch_text(page_url, user_agent)
    page_text = html_text(page_html)
    if not has_license_marker(page_html):
        raise ValueError("official pack page did not contain CC0 or free-commercial-use marker")
    drive_files = collect_google_drive_files(
        folder_id=drive_folder_id,
        user_agent=user_agent,
        max_depth=drive_depth,
        metadata_workers=metadata_workers,
    )
    items: list[DownloadItem] = []
    seen_destinations: set[str] = set()
    drive_url = google_drive_folder_url(drive_folder_id)
    for drive_file in drive_files:
        relative_path = safe_rel_path("/".join(drive_file.path_parts))
        destination = Path("sources", "quaternius", "game-kit", sanitize_component(slug), relative_path)
        destination_key = destination.as_posix().lower()
        if destination_key in seen_destinations:
            raise RuntimeError(f"Sanitized path collision in {title}: {'/'.join(drive_file.path_parts)}")
        seen_destinations.add(destination_key)
        items.append(
            DownloadItem(
                source=policy.source,
                asset_id=slug,
                asset_type="game-kit",
                title=title,
                source_url=page_url,
                license_name=policy.license_name,
                license_url=page_url,
                api_url=drive_url,
                url=drive_file.url,
                destination=destination,
                declared_size=drive_file.declared_size,
                md5=None,
                bundle_key=f"quaternius:game-kit:{slug}:{'/'.join(drive_file.path_parts)}",
            )
        )
    if not items:
        raise RuntimeError(f"No downloadable Google Drive files found for {title}")
    metadata = {
        "title": title,
        "description": str(pack.get("description") or page_text),
        "tags": list(pack.get("tags", ())) + ["quaternius", "game", "kit", "3d"],
    }
    return Candidate(
        source=policy.source,
        asset_id=slug,
        asset_type="game-kit",
        title=title,
        source_url=page_url,
        license_name=policy.license_name,
        license_url=page_url,
        score=score_asset(slug, metadata) + 25,
        tags=tuple(str(tag) for tag in metadata["tags"] if str(tag)),
        items=tuple(items),
    )


def quaternius_candidates(args: argparse.Namespace, user_agent: str) -> tuple[list[Candidate], list[dict[str, Any]]]:
    policy = source_policy("quaternius")
    candidates: list[Candidate] = []
    discovered_packs, rejections = discover_quaternius_drive_packs(user_agent)
    if args.quaternius_pack_limit is None:
        selected_packs = discovered_packs
    else:
        selected_packs = discovered_packs[: args.quaternius_pack_limit]
    if not selected_packs:
        logging.info("quaternius game-kit selected 0 of 0 discovered packs")
        return candidates, rejections

    pack_workers = min(args.quaternius_pack_workers, len(selected_packs))
    per_pack_metadata_workers = max(1, args.drive_metadata_workers // pack_workers)
    logging.info(
        "quaternius walking %s packs with %s pack workers and %s metadata workers per pack",
        len(selected_packs),
        pack_workers,
        per_pack_metadata_workers,
    )
    with concurrent.futures.ThreadPoolExecutor(max_workers=pack_workers) as executor:
        future_to_pack = {
            executor.submit(
                quaternius_candidate_from_pack,
                pack=pack,
                policy=policy,
                user_agent=user_agent,
                drive_depth=args.quaternius_drive_depth,
                metadata_workers=per_pack_metadata_workers,
            ): pack
            for pack in selected_packs
        }
        for future in concurrent.futures.as_completed(future_to_pack):
            pack = future_to_pack[future]
            slug = str(pack["slug"])
            title = str(pack["title"])
            try:
                candidate = future.result()
            except Exception as exc:
                logging.warning("quaternius pack rejected %s: %s", slug, exc)
                rejections.append(
                    {
                        "source": policy.source,
                        "asset_id": slug,
                        "asset_type": "game-kit",
                        "title": title,
                        "reason": str(exc),
                        "requested_profile": "official Quaternius page license marker + public Google Drive files with attachment Content-Length",
                    }
                )
                continue
            candidates.append(candidate)
            logging.info("quaternius pack accepted %s: %s files", candidate.asset_id, len(candidate.items))
    candidates.sort(key=lambda candidate: candidate.asset_id)
    logging.info("quaternius game-kit selected %s of %s discovered packs", len(candidates), len(selected_packs))
    return candidates, rejections


def select_candidates(candidates: list[Candidate], max_bytes: int) -> tuple[list[Candidate], list[dict[str, Any]]]:
    selected: list[Candidate] = []
    rejected: list[dict[str, Any]] = []
    used = 0
    ranked = sorted(
        candidates,
        key=lambda candidate: (
            ASSET_TYPE_PRIORITY.get(candidate.asset_type, 0),
            candidate.score,
            -sum(item.declared_size for item in candidate.items),
            candidate.source,
            candidate.asset_id,
        ),
        reverse=True,
    )
    for candidate in ranked:
        declared = sum(item.declared_size for item in candidate.items)
        if declared <= 0:
            rejected.append(
                {
                    "source": candidate.source,
                    "asset_id": candidate.asset_id,
                    "asset_type": candidate.asset_type,
                    "title": candidate.title,
                    "score": candidate.score,
                    "declared_size": declared,
                    "reason": "non-positive size",
                }
            )
            continue
        if used + declared > max_bytes:
            rejected.append(
                {
                    "source": candidate.source,
                    "asset_id": candidate.asset_id,
                    "asset_type": candidate.asset_type,
                    "title": candidate.title,
                    "score": candidate.score,
                    "declared_size": declared,
                    "reason": "run byte cap would be exceeded",
                }
            )
            continue
        selected.append(candidate)
        used += declared
    return selected, rejected


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def hash_file(path: Path, include_md5: bool) -> tuple[str, str | None]:
    sha = hashlib.sha256()
    md5 = hashlib.md5() if include_md5 else None
    with path.open("rb") as handle:
        for chunk in iter(lambda: handle.read(1024 * 1024), b""):
            sha.update(chunk)
            if md5 is not None:
                md5.update(chunk)
    return sha.hexdigest(), md5.hexdigest() if md5 is not None else None


def assert_under(parent: Path, child: Path) -> None:
    parent_resolved = parent.resolve()
    child_absolute = child if child.is_absolute() else Path.cwd() / child
    probe = child_absolute
    missing_parts: list[str] = []
    while not probe.exists() and probe != probe.parent:
        missing_parts.append(probe.name)
        probe = probe.parent
    child_resolved = probe.resolve()
    for part in reversed(missing_parts):
        child_resolved = child_resolved / part
    try:
        child_resolved.relative_to(parent_resolved)
    except ValueError as exc:
        raise ValueError(f"Refusing path outside intended directory: {child}") from exc


def download_item(vault_root: Path, item: DownloadItem, user_agent: str, retries: int) -> DownloadResult:
    destination = vault_root / item.destination
    assert_under(vault_root, destination)
    destination.parent.mkdir(parents=True, exist_ok=True)

    if destination.exists():
        actual_size = destination.stat().st_size
        if actual_size != item.declared_size:
            raise RuntimeError(
                f"Existing file size mismatch for {destination}: expected {item.declared_size}, got {actual_size}"
            )
        sha, md5_actual = hash_file(destination, item.md5 is not None)
        if item.md5 is not None and md5_actual != item.md5:
            raise RuntimeError(f"Existing file md5 mismatch for {destination}: expected {item.md5}, got {md5_actual}")
        logging.info("existing verified %s", destination)
        return DownloadResult(item, "existing_verified", actual_size, sha, md5_actual)

    part = destination.with_name(destination.name + ".part")
    if part.exists():
        raise RuntimeError(f"Partial download exists and must be inspected or removed manually: {part}")

    last_error: Exception | None = None
    for attempt in range(1, retries + 1):
        sha = hashlib.sha256()
        md5 = hashlib.md5() if item.md5 is not None else None
        bytes_written = 0
        try:
            request = urllib.request.Request(item.url, headers={"User-Agent": user_agent})
            with urllib.request.urlopen(request, timeout=120) as response, part.open("wb") as output:
                while True:
                    chunk = response.read(1024 * 1024)
                    if not chunk:
                        break
                    output.write(chunk)
                    sha.update(chunk)
                    if md5 is not None:
                        md5.update(chunk)
                    bytes_written += len(chunk)
            if bytes_written != item.declared_size:
                raise RuntimeError(
                    f"Downloaded size mismatch for {destination}: expected {item.declared_size}, got {bytes_written}"
                )
            md5_actual = md5.hexdigest() if md5 is not None else None
            if item.md5 is not None and md5_actual != item.md5:
                raise RuntimeError(f"Downloaded md5 mismatch for {destination}: expected {item.md5}, got {md5_actual}")
            part.replace(destination)
            logging.info("downloaded %s (%s bytes)", destination, bytes_written)
            return DownloadResult(item, "downloaded", bytes_written, sha.hexdigest(), md5_actual)
        except Exception as exc:
            last_error = exc
            if part.exists():
                part.unlink()
            logging.warning("download attempt %s/%s failed for %s: %s", attempt, retries, item.url, exc)
            if attempt < retries:
                time.sleep(1.5 * attempt)
    raise RuntimeError(f"Failed to download {item.url}: {last_error}")


def write_jsonl(path: Path, records: list[dict[str, Any]]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("a", encoding="utf-8") as handle:
        for record in records:
            handle.write(json.dumps(record, sort_keys=True) + "\n")


def result_record(vault_root: Path, result: DownloadResult) -> dict[str, Any]:
    item = result.item
    absolute = vault_root / item.destination
    return {
        "record_type": "download",
        "timestamp_utc": utc_now_iso(),
        "source": item.source,
        "asset_id": item.asset_id,
        "asset_type": item.asset_type,
        "title": item.title,
        "source_url": item.source_url,
        "license": item.license_name,
        "license_url": item.license_url,
        "api_url": item.api_url,
        "download_url": item.url,
        "bundle_key": item.bundle_key,
        "relative_path": str(item.destination).replace("\\", "/"),
        "absolute_path": str(absolute),
        "declared_size": item.declared_size,
        "bytes_on_disk": result.bytes_on_disk,
        "sha256": result.sha256,
        "md5_expected": item.md5,
        "md5_actual": result.md5_actual,
        "status": result.status,
        "extraction_key": item.extraction_key,
    }


def verify_zip_and_extract(vault_root: Path, item: DownloadItem) -> list[dict[str, Any]]:
    if item.extraction_key is None:
        return []
    archive = vault_root / item.destination
    extract_dir = vault_root / item.extraction_key
    marker = extract_dir / "_extraction_manifest.jsonl"
    if marker.exists():
        records = [json.loads(line) for line in marker.read_text(encoding="utf-8").splitlines() if line.strip()]
        for record in records:
            path = vault_root / record["relative_path"]
            if not path.exists():
                raise RuntimeError(f"Extraction manifest path missing: {path}")
            if path.stat().st_size != int(record["bytes_on_disk"]):
                raise RuntimeError(f"Extraction size mismatch: {path}")
            actual_sha = sha256_file(path)
            if actual_sha != record["sha256"]:
                raise RuntimeError(f"Extraction sha256 mismatch for {path}: expected {record['sha256']}, got {actual_sha}")
        logging.info("existing extraction verified %s", extract_dir)
        return records
    if extract_dir.exists() and any(extract_dir.iterdir()):
        raise RuntimeError(f"Extraction directory exists without manifest: {extract_dir}")

    temp_dir = extract_dir.with_name(extract_dir.name + f".extracting-{os.getpid()}")
    if temp_dir.exists():
        raise RuntimeError(f"Temporary extraction directory exists: {temp_dir}")
    temp_dir.mkdir(parents=True)
    records: list[dict[str, Any]] = []
    try:
        with zipfile.ZipFile(archive) as zf:
            bad_member = zf.testzip()
            if bad_member is not None:
                raise RuntimeError(f"Zip CRC failed for {archive}: {bad_member}")
            for member in zf.infolist():
                if member.is_dir():
                    continue
                member_path = safe_rel_path(member.filename)
                target = temp_dir / member_path
                assert_under(temp_dir, target)
                target.parent.mkdir(parents=True, exist_ok=True)
                with zf.open(member) as source, target.open("wb") as output:
                    shutil.copyfileobj(source, output)
                sha = sha256_file(target)
                rel_path = target.relative_to(vault_root).as_posix()
                records.append(
                    {
                        "record_type": "extraction",
                        "timestamp_utc": utc_now_iso(),
                        "source": item.source,
                        "asset_id": item.asset_id,
                        "asset_type": item.asset_type,
                        "title": item.title,
                        "archive_relative_path": item.destination.as_posix(),
                        "archive_absolute_path": str(archive),
                        "relative_path": rel_path,
                        "absolute_path": str(target),
                        "bytes_on_disk": target.stat().st_size,
                        "sha256": sha,
                        "license": item.license_name,
                        "license_url": item.license_url,
                        "source_url": item.source_url,
                        "bundle_key": item.bundle_key,
                        "extraction_key": item.extraction_key,
                    }
                )
        with (temp_dir / "_extraction_manifest.jsonl").open("w", encoding="utf-8") as handle:
            for record in records:
                final_record = dict(record)
                final_record["relative_path"] = final_record["relative_path"].replace(
                    temp_dir.relative_to(vault_root).as_posix(),
                    extract_dir.relative_to(vault_root).as_posix(),
                    1,
                )
                final_record["absolute_path"] = str(vault_root / final_record["relative_path"])
                handle.write(json.dumps(final_record, sort_keys=True) + "\n")
        extract_dir.parent.mkdir(parents=True, exist_ok=True)
        for attempt in range(1, 6):
            try:
                temp_dir.rename(extract_dir)
                break
            except PermissionError:
                if attempt == 5:
                    shutil.move(str(temp_dir), str(extract_dir))
                    break
                time.sleep(0.2 * attempt)
        final_records = [
            json.loads(line)
            for line in marker.read_text(encoding="utf-8").splitlines()
            if line.strip()
        ]
        logging.info("extracted %s files from %s", len(final_records), archive)
        return final_records
    except Exception:
        if temp_dir.exists():
            shutil.rmtree(temp_dir)
        raise


def load_existing_manifest_keys(manifest_path: Path) -> set[tuple[str, str, str]]:
    keys: set[tuple[str, str, str]] = set()
    if not manifest_path.exists():
        return keys
    with manifest_path.open("r", encoding="utf-8") as handle:
        for line in handle:
            if not line.strip():
                continue
            record = json.loads(line)
            if record.get("record_type") == "download":
                keys.add(("download", record["bundle_key"], record["relative_path"]))
            elif record.get("record_type") == "extraction":
                keys.add(("extraction", record["bundle_key"], record["relative_path"]))
    return keys


def append_new_manifest_records(manifest_path: Path, records: list[dict[str, Any]]) -> int:
    existing_keys = load_existing_manifest_keys(manifest_path)
    new_records = []
    for record in records:
        record_type = str(record.get("record_type", ""))
        key = (record_type, record["bundle_key"], record["relative_path"])
        if key not in existing_keys:
            new_records.append(record)
            existing_keys.add(key)
    write_jsonl(manifest_path, new_records)
    return len(new_records)


def dir_size(path: Path) -> int:
    if not path.exists():
        return 0
    total = 0
    for root, _, files in os.walk(path):
        for file_name in files:
            total += (Path(root) / file_name).stat().st_size
    return total


def file_count(path: Path, pattern: str = "*") -> int:
    if not path.exists():
        return 0
    return sum(1 for entry in path.rglob(pattern) if entry.is_file())


def read_jsonl_records(path: Path) -> list[dict[str, Any]]:
    if not path.exists():
        return []
    records: list[dict[str, Any]] = []
    with path.open("r", encoding="utf-8") as handle:
        for line in handle:
            if line.strip():
                records.append(json.loads(line))
    return records


def count_by(records: list[dict[str, Any]], key: str) -> dict[str, int]:
    counts: dict[str, int] = {}
    for record in records:
        value = str(record.get(key, ""))
        counts[value] = counts.get(value, 0) + 1
    return dict(sorted(counts.items()))


def make_vault_state_summary(
    *,
    vault_root: Path,
    manifest_path: Path,
    extraction_manifest_path: Path,
    latest_run_summary_path: Path,
) -> dict[str, Any]:
    download_records = read_jsonl_records(manifest_path)
    extraction_records = read_jsonl_records(extraction_manifest_path)
    return {
        "timestamp_utc": utc_now_iso(),
        "vault_root": str(vault_root),
        "latest_run_summary": str(latest_run_summary_path),
        "source_of_truth": {
            "download_manifest": str(manifest_path),
            "extraction_manifest": str(extraction_manifest_path),
            "asset_files_root": str(vault_root / "sources"),
            "extracted_files_root": str(vault_root / "extracted"),
        },
        "download_manifest_records": len(download_records),
        "extraction_manifest_records": len(extraction_records),
        "download_records_by_source": count_by(download_records, "source"),
        "download_records_by_asset_type": count_by(download_records, "asset_type"),
        "source_file_count": file_count(vault_root / "sources"),
        "source_bytes_on_disk": dir_size(vault_root / "sources"),
        "extracted_file_count": file_count(vault_root / "extracted"),
        "extracted_bytes_on_disk": dir_size(vault_root / "extracted"),
        "part_file_count": file_count(vault_root / "sources", "*.part"),
    }


def build_candidates(args: argparse.Namespace) -> tuple[list[Candidate], list[dict[str, Any]]]:
    candidates: list[Candidate] = []
    rejections: list[dict[str, Any]] = []
    sources = args.source or ["polyhaven", "ambientcg"]
    for name in sources:
        source_policy(name)
    if "polyhaven" in sources:
        source_candidates, source_rejections = polyhaven_candidates(args, args.user_agent)
        candidates.extend(source_candidates)
        rejections.extend(source_rejections)
    if "ambientcg" in sources:
        source_candidates, source_rejections = ambientcg_candidates(args, args.user_agent)
        candidates.extend(source_candidates)
        rejections.extend(source_rejections)
    if "kenney" in sources:
        source_candidates, source_rejections = kenney_candidates(args, args.user_agent)
        candidates.extend(source_candidates)
        rejections.extend(source_rejections)
    if "kaykit" in sources:
        source_candidates, source_rejections = kaykit_candidates(args, args.user_agent)
        candidates.extend(source_candidates)
        rejections.extend(source_rejections)
    if "quaternius" in sources:
        source_candidates, source_rejections = quaternius_candidates(args, args.user_agent)
        candidates.extend(source_candidates)
        rejections.extend(source_rejections)
    return candidates, rejections


def make_summary(
    *,
    args: argparse.Namespace,
    log_path: Path,
    selected: list[Candidate],
    selection_rejections: list[dict[str, Any]],
    source_rejections: list[dict[str, Any]],
    download_records: list[dict[str, Any]],
    extraction_records: list[dict[str, Any]],
    manifest_path: Path,
    extraction_manifest_path: Path,
) -> dict[str, Any]:
    vault_root = Path(args.vault_root)
    by_source: dict[str, int] = {}
    by_type: dict[str, int] = {}
    for record in download_records:
        by_source[record["source"]] = by_source.get(record["source"], 0) + 1
        by_type[record["asset_type"]] = by_type.get(record["asset_type"], 0) + 1
    return {
        "timestamp_utc": utc_now_iso(),
        "vault_root": str(vault_root),
        "source_of_truth": {
            "download_manifest": str(manifest_path),
            "extraction_manifest": str(extraction_manifest_path),
            "asset_files_root": str(vault_root / "sources"),
            "extracted_files_root": str(vault_root / "extracted"),
        },
        "log_path": str(log_path),
        "allowed_sources": {name: dataclasses.asdict(policy) for name, policy in sorted(POLICIES.items())},
        "requested_sources": args.source or ["polyhaven", "ambientcg"],
        "byte_cap": int(args.max_gb * BYTES_PER_GB),
        "selected_asset_count": len(selected),
        "selected_declared_bytes": sum(sum(item.declared_size for item in candidate.items) for candidate in selected),
        "download_record_count": len(download_records),
        "download_bytes_on_disk": sum(int(record["bytes_on_disk"]) for record in download_records),
        "extraction_record_count": len(extraction_records),
        "extraction_bytes_on_disk": sum(int(record["bytes_on_disk"]) for record in extraction_records),
        "by_source_download_records": by_source,
        "by_asset_type_download_records": by_type,
        "source_rejection_count": len(source_rejections),
        "selection_rejection_count": len(selection_rejections),
        "source_rejections_sample": source_rejections[:25],
        "selection_rejections_sample": selection_rejections[:25],
        "vault_sources_bytes_after_run": dir_size(vault_root / "sources"),
        "vault_extracted_bytes_after_run": dir_size(vault_root / "extracted"),
    }


def parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--vault-root", type=Path, default=DEFAULT_VAULT_ROOT)
    parser.add_argument("--source", action="append", choices=sorted(POLICIES), help="Allowed source to use; repeatable.")
    parser.add_argument("--max-gb", type=float, default=300.0, help="Maximum declared download bytes for this run.")
    parser.add_argument("--min-free-gb", type=float, default=50.0, help="Minimum free disk space to preserve.")
    parser.add_argument("--download-workers", type=int, default=8)
    parser.add_argument("--retries", type=int, default=3)
    parser.add_argument("--user-agent", default=DEFAULT_USER_AGENT)
    parser.add_argument("--poly-model-limit", type=int, default=80)
    parser.add_argument("--poly-texture-limit", type=int, default=160)
    parser.add_argument("--poly-hdri-limit", type=int, default=40)
    parser.add_argument("--poly-model-resolution", default="2k")
    parser.add_argument("--poly-surface-resolution", default="4k")
    parser.add_argument("--poly-hdri-resolution", default="4k")
    parser.add_argument("--ambient-material-limit", type=int, default=250)
    parser.add_argument("--ambient-terrain-limit", type=int, default=39)
    parser.add_argument("--ambient-hdri-limit", type=int, default=30)
    parser.add_argument("--ambient-model-limit", type=int, default=20)
    parser.add_argument("--ambient-material-resolution", default="4K-JPG")
    parser.add_argument("--ambient-terrain-resolution", default="4K-JPG")
    parser.add_argument("--ambient-terrain-obj-resolution", default="1K")
    parser.add_argument("--ambient-hdri-resolution", default="4K-JPG")
    parser.add_argument("--ambient-model-resolution", default="LQ-2K-JPG")
    parser.add_argument("--include-ambient-terrain-obj", action=argparse.BooleanOptionalAction, default=True)
    parser.add_argument("--kenney-pack-limit", type=int, default=len(KENNEY_PACK_SLUGS))
    parser.add_argument("--kaykit-repo-limit", type=int, default=len(KAYKIT_REPO_ALLOWLIST))
    parser.add_argument("--quaternius-pack-limit", type=int, default=None)
    parser.add_argument("--quaternius-pack-workers", type=int, default=8)
    parser.add_argument("--quaternius-drive-depth", type=int, default=4)
    parser.add_argument("--drive-metadata-workers", type=int, default=12)
    parser.add_argument("--extract-zips", dest="extract_zips", action=argparse.BooleanOptionalAction, default=True)
    parser.add_argument("--extract-ambient-zips", dest="extract_zips", action=argparse.BooleanOptionalAction)
    args = parser.parse_args(argv)
    if args.max_gb <= 0:
        parser.error("--max-gb must be greater than zero")
    if args.download_workers < 1:
        parser.error("--download-workers must be at least 1")
    if args.retries < 1:
        parser.error("--retries must be at least 1")
    if args.kaykit_repo_limit < 0:
        parser.error("--kaykit-repo-limit must be at least 0")
    if args.quaternius_pack_limit is not None and args.quaternius_pack_limit < 0:
        parser.error("--quaternius-pack-limit must be at least 0")
    if args.quaternius_pack_workers < 1:
        parser.error("--quaternius-pack-workers must be at least 1")
    if args.quaternius_drive_depth < 0:
        parser.error("--quaternius-drive-depth must be at least 0")
    if args.drive_metadata_workers < 1:
        parser.error("--drive-metadata-workers must be at least 1")
    return args


def main(argv: list[str]) -> int:
    args = parse_args(argv)
    vault_root: Path = args.vault_root
    vault_root.mkdir(parents=True, exist_ok=True)
    log_path = setup_logging(vault_root)
    manifest_dir = vault_root / "manifests"
    manifest_path = manifest_dir / "asset_intake_manifest.jsonl"
    extraction_manifest_path = manifest_dir / "asset_extraction_manifest.jsonl"
    summary_path = manifest_dir / "asset_intake_summary.json"
    vault_state_summary_path = manifest_dir / "asset_vault_state_summary.json"

    logging.info("vault_root=%s", vault_root)
    logging.info("download cap %.2f GiB", args.max_gb)
    usage = shutil.disk_usage(vault_root.anchor or vault_root)
    if usage.free < int(args.min_free_gb * BYTES_PER_GB):
        raise RuntimeError(
            f"Free disk below guard before intake: {usage.free} bytes free, "
            f"minimum is {int(args.min_free_gb * BYTES_PER_GB)}"
        )

    candidates, source_rejections = build_candidates(args)
    if not candidates:
        raise RuntimeError("No candidates were produced from the allowed sources")
    selected, selection_rejections = select_candidates(candidates, int(args.max_gb * BYTES_PER_GB))
    if not selected:
        raise RuntimeError("No assets selected; byte cap or filters rejected every candidate")

    selected_declared = sum(sum(item.declared_size for item in candidate.items) for candidate in selected)
    if selected_declared > usage.free - int(args.min_free_gb * BYTES_PER_GB):
        raise RuntimeError(
            f"Selected downloads require {selected_declared} bytes, which would violate "
            f"the {args.min_free_gb:.2f} GiB free-space guard"
        )

    items = [item for candidate in selected for item in candidate.items]
    logging.info("selected %s assets, %s files, %s declared bytes", len(selected), len(items), selected_declared)

    results: list[DownloadResult] = []
    download_records: list[dict[str, Any]] = []
    download_errors: list[str] = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=args.download_workers) as executor:
        future_to_item = {
            executor.submit(download_item, vault_root, item, args.user_agent, args.retries): item for item in items
        }
        for future in concurrent.futures.as_completed(future_to_item):
            item = future_to_item[future]
            try:
                result = future.result()
            except Exception as exc:
                message = f"{item.bundle_key} -> {item.url}: {exc}"
                logging.error("download failed after retries: %s", message)
                download_errors.append(message)
                continue
            results.append(result)
            record = result_record(vault_root, result)
            download_records.append(record)
            append_new_manifest_records(manifest_path, [record])

    download_records = sorted(download_records, key=lambda record: record["relative_path"])
    logging.info("verified %s download records in %s", len(download_records), manifest_path)
    if download_errors:
        error_path = manifest_dir / f"asset_intake_errors_{dt.datetime.now().strftime('%Y%m%d_%H%M%S')}.json"
        error_path.write_text(json.dumps({"timestamp_utc": utc_now_iso(), "errors": download_errors}, indent=2), encoding="utf-8")
        raise RuntimeError(f"{len(download_errors)} downloads failed; details written to {error_path}")

    extraction_records: list[dict[str, Any]] = []
    if args.extract_zips:
        for item in sorted((result.item for result in results if result.item.extraction_key), key=lambda entry: entry.bundle_key):
            extraction_records.extend(verify_zip_and_extract(vault_root, item))
        appended_extractions = append_new_manifest_records(extraction_manifest_path, extraction_records)
        logging.info("wrote %s new extraction manifest records to %s", appended_extractions, extraction_manifest_path)

    summary = make_summary(
        args=args,
        log_path=log_path,
        selected=selected,
        selection_rejections=selection_rejections,
        source_rejections=source_rejections,
        download_records=download_records,
        extraction_records=extraction_records,
        manifest_path=manifest_path,
        extraction_manifest_path=extraction_manifest_path,
    )
    manifest_dir.mkdir(parents=True, exist_ok=True)
    summary_path.write_text(json.dumps(summary, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    vault_state_summary = make_vault_state_summary(
        vault_root=vault_root,
        manifest_path=manifest_path,
        extraction_manifest_path=extraction_manifest_path,
        latest_run_summary_path=summary_path,
    )
    vault_state_summary_path.write_text(json.dumps(vault_state_summary, indent=2, sort_keys=True) + "\n", encoding="utf-8")
    logging.info("summary written to %s", summary_path)
    logging.info("vault state summary written to %s", vault_state_summary_path)
    logging.info(
        "complete: %s download records, %.3f GiB downloaded/verified",
        len(download_records),
        summary["download_bytes_on_disk"] / BYTES_PER_GB,
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv[1:]))
