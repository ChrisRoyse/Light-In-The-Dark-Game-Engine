# Asset Foundation

The editor world view cannot reach the README visual targets with procedural
placeholder shapes alone. The current priority is a local asset vault with real
meshes, terrain, PBR materials, HDRIs, props, and later curated stylized packs.

## Source Of Truth

Large binaries are stored in the repo working tree but outside git at
`C:\code\GameEditor\local-asset-vault`.

- Download manifest:
  `C:\code\GameEditor\local-asset-vault\manifests\asset_intake_manifest.jsonl`
- Extraction manifest:
  `C:\code\GameEditor\local-asset-vault\manifests\asset_extraction_manifest.jsonl`
- Run summary:
  `C:\code\GameEditor\local-asset-vault\manifests\asset_intake_summary.json`
- Aggregate vault state summary:
  `C:\code\GameEditor\local-asset-vault\manifests\asset_vault_state_summary.json`
- Downloaded source files: `C:\code\GameEditor\local-asset-vault\sources`
- Extracted usable files: `C:\code\GameEditor\local-asset-vault\extracted`

The vault path is gitignored. Do not commit downloaded binary assets.

## Quality Bar

The asset library must support the README-grade editor and gameplay references:
`docs/readme/ED11-world-view.png`, `ED01-editor-shell.png`,
`ED06-material-assets.png`, `ED12-play-topdown.png`, `ED13-play-firstperson.png`,
and gameplay references such as `GP01-town.png` and `GP05-dungeon.png`.

The first library pass prioritizes:

- game-ready environment kits for medieval/fantasy towns, ruins, dungeons,
  props, trees, rocks, torches, walls, floors, and set dressing;
- PBR materials for stone, cobblestone, brick, dirt, moss, wood, lava/volcanic
  ground, terrain, and dungeon walls;
- HDRIs for credible viewport lighting and material preview;
- explicit license/provenance records for every downloaded file.

## Allowed Initial Sources

- Poly Haven: CC0 assets; public API exposes asset lists, download URLs, hashes,
  and file sizes. API use must include a unique User-Agent and commercial API
  usage needs a separate license/sponsorship discussion.
- ambientCG: CC0 assets; API v3 exposes searchable metadata and downloads.
- Kenney: CC0 game-ready packs; official asset pages expose direct zip downloads
  and a CC0 marker.

No other source is approved until its license and redistribution terms are
verified from an official source or from a downloaded license file.

Quaternius and KayKit are high-value candidates for the next game-ready pass:
their official/itch pages describe CC0 fantasy, medieval, dungeon, prop, and
character packs that match the README direction, but the free downloads are
behind site or itch flows instead of stable direct package URLs. Add them only
through a sanctioned download path with per-file provenance.

## Intake Contract

Run:

```powershell
python scripts\assets\intake_cc0_assets.py --max-gb 20 --download-workers 8
```

The script:

- accepts only allowlisted CC0 source/license pairs;
- downloads exact requested profiles instead of silently downgrading quality;
- verifies Poly Haven MD5 checksums and records SHA-256 for every download;
- extracts ambientCG zips into manifest-backed directories;
- fails on partial downloads, size/hash mismatches, and ambiguous extracted
  directories;
- writes logs under `D:\LitDAssetLibrary\logs`.

Manual Full State Verification must read the manifest and the actual files on
disk after any run. Script success alone is not proof that the vault is correct.
