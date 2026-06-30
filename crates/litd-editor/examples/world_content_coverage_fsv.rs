use std::{collections::BTreeMap, env, fs, path::PathBuf};

use litd_editor::{
    world_content_coverage::{
        WorldContentCoverageLedger, WorldContentCoverageReport, WorldContentCoverageSpec,
        WorldCoverageBucketSpec, WorldCoverageStatus, analyze_world_content_coverage,
        build_world_content_coverage_ledger, parse_world_content_coverage_ledger,
        read_world_content_coverage_ledger, write_world_content_coverage_ledger,
    },
    world_memory::{
        WorldMemoryConstellation, WorldMemoryFeatureVector, WorldMemoryIndex, WorldMemoryLens,
        WorldMemoryLensKind, WorldMemorySlotKind, WorldMemorySourceKind, typed_slot,
    },
};
use serde_json::json;
use sha2::{Digest, Sha256};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    litd_engine::init_logging();
    let output_path = env::var("LITD_WORLD_CONTENT_COVERAGE_FSV")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            PathBuf::from("target/fsv/issue1202_world_content_coverage/manual-fsv.json")
        });
    let root = output_path
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/fsv/issue1202_world_content_coverage"));
    fs::create_dir_all(&root)?;
    let state_path = root.join("world-content-coverage-ledger.json");
    let aster_dir = root.join("aster");
    let before = path_state(&output_path, &state_path, &aster_dir)?;

    let problem = analyze_world_content_coverage(
        "issue1202 deliberate content gap and abundance fixture",
        &problem_index(),
        &coverage_spec("issue1202-fsv-problem"),
    )?;
    let balanced = analyze_world_content_coverage(
        "issue1202 balanced edge fixture",
        &balanced_index(),
        &coverage_spec("issue1202-fsv-balanced"),
    )?;
    let single = analyze_world_content_coverage(
        "issue1202 single-item edge fixture",
        &single_item_index(),
        &single_item_spec(),
    )?;
    let boundary = analyze_world_content_coverage(
        "issue1202 threshold boundary edge fixture",
        &threshold_boundary_index(),
        &threshold_boundary_spec(),
    )?;
    verify_expected(&problem, &balanced, &single, &boundary)?;

    let ledger = build_world_content_coverage_ledger(
        "issue1202-world-content-coverage-fsv",
        vec![
            problem.clone(),
            balanced.clone(),
            single.clone(),
            boundary.clone(),
        ],
    )?;
    let writeback = write_world_content_coverage_ledger(&state_path, &aster_dir, &ledger)?;
    let readback = read_world_content_coverage_ledger(&aster_dir, &ledger.ledger_id)?
        .ok_or("missing world-content coverage ledger")?;
    let disk_bytes = fs::read(&state_path)?;
    if disk_bytes != readback.bytes {
        return Err(
            "state file bytes differ from Aster world-content coverage ledger bytes".into(),
        );
    }
    let parsed = parse_world_content_coverage_ledger(&readback.bytes)?;
    verify_ledger(&parsed)?;
    let aster_stats = dir_stats(&aster_dir)?;
    let document = json!({
        "schema": "litd.issue1202.world_content_coverage_fsv.v1",
        "issue": 1202,
        "source_of_truth": "Aster world-content coverage ledger row and JSON mirror readback",
        "research_applied": [
            "content coverage should use explicit measurable buckets/ratios",
            "DDA abundance should report measured and derived signal counts",
            "cross-lens blind spots should be explicit rather than hidden by nearest-neighbor results"
        ],
        "before": before,
        "happy_path": {
            "before": {"places": 2, "items": 3, "expected": "missing mid-water place plus too many swords"},
            "after": summarize(&problem)
        },
        "edges": [
            {"edge": "balanced_world_reports_none", "before": {"places": 1, "items": 1}, "after": summarize(&balanced)},
            {"edge": "single_item_corpus", "before": {"places": 1, "items": 0}, "after": summarize(&single)},
            {"edge": "threshold_boundary_inclusive", "before": {"items": 2, "expected_sword_share_milli": 500}, "after": summarize(&boundary)}
        ],
        "readback": {
            "state_path": state_path,
            "manual_output_path": output_path,
            "state_sha256": sha256_hex(&disk_bytes),
            "aster_sha256": readback.sha256,
            "writeback_sha256": writeback.sha256,
            "state_matches_aster": disk_bytes == readback.bytes,
            "ledger_id": parsed.ledger_id,
            "report_count": parsed.report_count,
            "finding_count": readback.finding_count,
            "graph_rows": readback.graph_rows,
            "seq": readback.seq,
            "aster_file_count": aster_stats.0,
            "aster_file_bytes": aster_stats.1
        }
    });
    write_document_with_final_state(&output_path, document)?;
    println!(
        "wrote issue1202 world content coverage FSV to {}",
        output_path.display()
    );
    println!(
        "ledger reports={} findings={} graph_rows={} state_matches_aster={} sha={}",
        parsed.report_count,
        readback.finding_count,
        readback.graph_rows,
        disk_bytes == readback.bytes,
        readback.sha256
    );
    println!(
        "happy status={:?} findings={} blind_spots={} materialized={}",
        problem.status,
        problem.findings.len(),
        problem.lens_blind_spots.len(),
        problem.materialized_count
    );
    Ok(())
}

fn verify_expected(
    problem: &WorldContentCoverageReport,
    balanced: &WorldContentCoverageReport,
    single: &WorldContentCoverageReport,
    boundary: &WorldContentCoverageReport,
) -> Result<(), Box<dyn std::error::Error>> {
    if problem.status != WorldCoverageStatus::Findings
        || bucket(problem, "mid_water_place").match_count != 0
        || bucket(problem, "sword_item").match_count != 3
        || problem.lens_blind_spots.len() != 1
    {
        return Err("problem coverage fixture did not expose expected findings".into());
    }
    if balanced.status != WorldCoverageStatus::Balanced || !balanced.findings.is_empty() {
        return Err("balanced world did not report clean".into());
    }
    if single.status != WorldCoverageStatus::Balanced
        || single.abundance.n_constellations != 1
        || single.materialized_count != 1
    {
        return Err("single-item edge did not stay balanced with one Loom xterm".into());
    }
    if boundary.status != WorldCoverageStatus::Balanced
        || bucket(boundary, "sword_item").share_milli != 500
    {
        return Err("threshold boundary was not inclusive".into());
    }
    Ok(())
}

fn verify_ledger(ledger: &WorldContentCoverageLedger) -> Result<(), Box<dyn std::error::Error>> {
    if ledger.report_count != 4 {
        return Err("ledger did not persist four coverage reports".into());
    }
    verify_expected(
        report(ledger, "issue1202-fsv-problem")?,
        report(ledger, "issue1202-fsv-balanced")?,
        report(ledger, "issue1202-fsv-single")?,
        report(ledger, "issue1202-fsv-boundary")?,
    )
}

fn report<'a>(
    ledger: &'a WorldContentCoverageLedger,
    analysis_id: &str,
) -> Result<&'a WorldContentCoverageReport, Box<dyn std::error::Error>> {
    ledger
        .reports
        .iter()
        .find(|report| report.analysis_id == analysis_id)
        .ok_or_else(|| format!("missing report {analysis_id}").into())
}

fn summarize(report: &WorldContentCoverageReport) -> serde_json::Value {
    json!({
        "analysis_id": report.analysis_id,
        "status": report.status,
        "findings": report.findings,
        "lens_blind_spots": report.lens_blind_spots,
        "buckets": report.bucket_reports,
        "abundance": report.abundance,
        "measured_count": report.measured_count,
        "materialized_count": report.materialized_count,
        "agreement_edges": report.agreement_edges
    })
}

fn bucket<'a>(report: &'a WorldContentCoverageReport, id: &str) -> &'a WorldCoverageBucketReport {
    report
        .bucket_reports
        .iter()
        .find(|bucket| bucket.bucket_id == id)
        .unwrap()
}

use litd_editor::world_content_coverage::WorldCoverageBucketReport;

fn coverage_spec(analysis_id: &str) -> WorldContentCoverageSpec {
    WorldContentCoverageSpec {
        analysis_id: analysis_id.to_string(),
        source_index_id: "issue1202-world-memory".to_string(),
        requested_by: "issue1202-fsv".to_string(),
        buckets: vec![
            bucket_spec(
                "mid_water_place",
                WorldMemorySourceKind::Place,
                "water mid",
                1,
                None,
                1,
                None,
            ),
            bucket_spec(
                "sword_item",
                WorldMemorySourceKind::Item,
                "sword",
                0,
                Some(1),
                0,
                None,
            ),
        ],
    }
}

fn single_item_spec() -> WorldContentCoverageSpec {
    WorldContentCoverageSpec {
        analysis_id: "issue1202-fsv-single".to_string(),
        source_index_id: "issue1202-world-memory".to_string(),
        requested_by: "issue1202-fsv".to_string(),
        buckets: vec![bucket_spec(
            "mid_water_place",
            WorldMemorySourceKind::Place,
            "water mid",
            1,
            Some(1),
            1000,
            Some(1000),
        )],
    }
}

fn threshold_boundary_spec() -> WorldContentCoverageSpec {
    WorldContentCoverageSpec {
        analysis_id: "issue1202-fsv-boundary".to_string(),
        source_index_id: "issue1202-world-memory".to_string(),
        requested_by: "issue1202-fsv".to_string(),
        buckets: vec![bucket_spec(
            "sword_item",
            WorldMemorySourceKind::Item,
            "sword",
            1,
            Some(1),
            500,
            Some(500),
        )],
    }
}

fn bucket_spec(
    id: &str,
    source_kind: WorldMemorySourceKind,
    terms: &str,
    min_count: usize,
    max_count: Option<usize>,
    min_share_milli: u16,
    max_share_milli: Option<u16>,
) -> WorldCoverageBucketSpec {
    WorldCoverageBucketSpec {
        bucket_id: id.to_string(),
        label: id.replace('_', " "),
        lens: WorldMemoryLensKind::Structured,
        source_kinds: vec![source_kind],
        required_terms: terms.split_whitespace().map(str::to_string).collect(),
        min_count,
        max_count,
        min_share_milli,
        max_share_milli,
    }
}

fn problem_index() -> WorldMemoryIndex {
    index(vec![
        content(
            WorldMemorySourceKind::Place,
            "forest",
            "forest zone",
            "biome forest tier low",
            [10, 1],
            [9, 1],
        ),
        content(
            WorldMemorySourceKind::Place,
            "water-rumor",
            "water mid grotto",
            "biome desert tier high",
            [1, 10],
            [10, 0],
        ),
        sword("sword-1"),
        sword("sword-2"),
        sword("sword-3"),
    ])
}

fn balanced_index() -> WorldMemoryIndex {
    index(vec![
        content(
            WorldMemorySourceKind::Place,
            "water-mid",
            "water mid cove",
            "biome water tier mid",
            [1, 10],
            [1, 9],
        ),
        sword("sword-1"),
    ])
}

fn single_item_index() -> WorldMemoryIndex {
    index(vec![content(
        WorldMemorySourceKind::Place,
        "water-mid",
        "water mid cove",
        "biome water tier mid",
        [1, 10],
        [1, 9],
    )])
}

fn threshold_boundary_index() -> WorldMemoryIndex {
    index(vec![
        sword("sword-1"),
        content(
            WorldMemorySourceKind::Item,
            "shield",
            "iron shield",
            "category armor shield",
            [4, 2],
            [4, 2],
        ),
    ])
}

fn sword(id: &str) -> WorldMemoryConstellation {
    content(
        WorldMemorySourceKind::Item,
        id,
        "iron sword",
        "category weapon sword",
        [5, 0],
        [5, 0],
    )
}

fn index(constellations: Vec<WorldMemoryConstellation>) -> WorldMemoryIndex {
    WorldMemoryIndex {
        schema: "litd.authoring.world_memory.v2.no_flatten_slots".to_string(),
        source_of_truth: "issue1202 hand-authored world-memory coverage fixture".to_string(),
        world_count: 1,
        constellation_count: constellations.len(),
        constellations,
        conflicts: Vec::new(),
    }
}

fn content(
    kind: WorldMemorySourceKind,
    id: &str,
    text: &str,
    structured: &str,
    text_vector: [i32; 2],
    structured_vector: [i32; 2],
) -> WorldMemoryConstellation {
    let text_lens = lens(text);
    let structured_lens = lens(structured);
    let slots = vec![
        typed_slot(
            WorldMemorySlotKind::Text,
            id,
            Some(&text_lens),
            Vec::new(),
            [],
        ),
        typed_slot(
            WorldMemorySlotKind::Structured,
            id,
            Some(&structured_lens),
            Vec::new(),
            [],
        ),
        typed_slot(
            WorldMemorySlotKind::VectorSet,
            id,
            None,
            vec![
                vector(id, WorldMemoryLensKind::Text, text_vector),
                vector(id, WorldMemoryLensKind::Structured, structured_vector),
            ],
            [("vector_source", "issue1202_hand_vectors".to_string())],
        ),
    ];
    let mut lenses = BTreeMap::new();
    lenses.insert(WorldMemoryLensKind::Text, text_lens);
    lenses.insert(WorldMemoryLensKind::Structured, structured_lens);
    WorldMemoryConstellation {
        constellation_id: format!("issue1202-world::{kind:?}::{id}"),
        world_id: "issue1202-world".to_string(),
        source_kind: kind,
        source_id: id.to_string(),
        title: id.to_string(),
        source_fingerprint: format!("fingerprint-{id}"),
        provenance_refs: vec![format!("Aster://issue1202/{id}")],
        lenses,
        slots,
        reuse_prompt: None,
    }
}

fn lens(text: &str) -> WorldMemoryLens {
    let mut terms = BTreeMap::new();
    for token in text
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
    {
        *terms.entry(token.to_ascii_lowercase()).or_insert(0) += 1;
    }
    WorldMemoryLens {
        text: text.to_string(),
        terms,
    }
}

fn vector(
    source_id: &str,
    source_lens: WorldMemoryLensKind,
    values: [i32; 2],
) -> WorldMemoryFeatureVector {
    WorldMemoryFeatureVector {
        vector_id: format!("{source_id}::{source_lens:?}"),
        source_lens,
        dimension: 2,
        values: values.to_vec(),
    }
}

fn path_state(
    output_path: &PathBuf,
    state_path: &PathBuf,
    aster_dir: &PathBuf,
) -> Result<serde_json::Value, Box<dyn std::error::Error>> {
    let aster_stats = dir_stats(aster_dir)?;
    Ok(json!({
        "output_exists": output_path.exists(),
        "state_exists": state_path.exists(),
        "aster_exists": aster_dir.exists(),
        "aster_file_count": aster_stats.0,
        "aster_file_bytes": aster_stats.1
    }))
}

fn dir_stats(path: &PathBuf) -> Result<(usize, u64), Box<dyn std::error::Error>> {
    if !path.exists() {
        return Ok((0, 0));
    }
    let mut stack = vec![path.clone()];
    let mut count = 0;
    let mut bytes = 0;
    while let Some(current) = stack.pop() {
        for entry in fs::read_dir(current)? {
            let entry = entry?;
            let metadata = entry.metadata()?;
            if metadata.is_dir() {
                stack.push(entry.path());
            } else {
                count += 1;
                bytes += metadata.len();
            }
        }
    }
    Ok((count, bytes))
}

fn write_document_with_final_state(
    path: &PathBuf,
    mut document: serde_json::Value,
) -> Result<(), Box<dyn std::error::Error>> {
    document["after_artifact_write"] = json!({"output_path": path});
    let bytes = serde_json::to_vec_pretty(&document)?;
    fs::write(path, &bytes)?;
    let readback = fs::read(path)?;
    if readback != bytes {
        return Err("manual FSV artifact bytes differed after readback".into());
    }
    Ok(())
}

fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}
