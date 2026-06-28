from __future__ import annotations

import concurrent.futures
import html as html_lib
import json
import re
import urllib.error
import urllib.parse
import urllib.request
from typing import Any

from .models import DriveEntry, DriveFile
from .utils import sanitize_component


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
        (" Unknown", "file"),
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
