use super::{evaluate_dedup, metadata_text, search_media_index};
use crate::media_ingest_store::new_media_index;
use crate::media_ingest_types::{
    MediaDedupDecision, MediaDedupPolicy, MediaIndex, MediaIndexEntry, MediaIngestRequest, MediaKind,
};
use crate::tct_cosine::token_counts;

fn request(media_id: &str, title: &str, tags: &[&str], desc: &str) -> MediaIngestRequest {
    MediaIngestRequest {
        request_id: format!("req-{media_id}"),
        requested_by: "test-suite".to_string(),
        media_id: media_id.to_string(),
        kind: MediaKind::Unit,
        source_relative_path: "extracted/x/model.glb".to_string(),
        title: title.to_string(),
        description: desc.to_string(),
        tags: tags.iter().map(|tag| tag.to_string()).collect(),
        source_refs: vec!["issue:#790".to_string()],
    }
}

fn entry(media_id: &str, kind: MediaKind, sha: &str, text: &str) -> MediaIndexEntry {
    MediaIndexEntry {
        media_id: media_id.to_string(),
        kind,
        content_address: format!("litd.media.sha256.{sha}"),
        content_sha256: sha.to_string(),
        bytes_on_disk: 128,
        relative_path: "extracted/x/model.glb".to_string(),
        title: media_id.to_string(),
        description: String::new(),
        tags: Vec::new(),
        source_refs: Vec::new(),
        metadata_text: text.to_string(),
        metadata_terms: token_counts(text),
        ingested_seq: 1,
    }
}

fn index_with(entries: Vec<MediaIndexEntry>) -> MediaIndex {
    let mut index = new_media_index("test-index").unwrap();
    index.update_count = entries.len() as u64;
    index.entries = entries;
    index
}

#[test]
fn metadata_text_is_deterministic_and_ordered() {
    let request = request("ranger", "Ashen Ranger", &["stealth", "ranged"], "a scout");
    let text = metadata_text(&request);
    assert_eq!(metadata_text(&request), text);
    assert!(text.starts_with("unit Ashen Ranger"));
    assert!(text.contains("stealth"));
    assert!(text.contains("issue:#790"));
}

#[test]
fn exact_content_duplicate_is_blocked() {
    let sha = "a".repeat(64);
    let index = index_with(vec![entry("first", MediaKind::Unit, &sha, "ashen ranger scout")]);
    let terms = token_counts("totally different metadata words");
    let decision = evaluate_dedup(
        &index,
        MediaKind::Unit,
        &sha,
        &terms,
        &MediaDedupPolicy::default(),
    );
    assert_eq!(
        decision,
        MediaDedupDecision::ExactDuplicate {
            matched_media_id: "first".to_string()
        }
    );
}

#[test]
fn near_duplicate_metadata_is_blocked() {
    let index = index_with(vec![entry(
        "first",
        MediaKind::Unit,
        &"a".repeat(64),
        "ashen ranger stealth scout unit",
    )]);
    let terms = token_counts("ashen ranger stealth scout unit");
    let decision = evaluate_dedup(
        &index,
        MediaKind::Unit,
        &"b".repeat(64),
        &terms,
        &MediaDedupPolicy::default(),
    );
    match decision {
        MediaDedupDecision::NearDuplicate {
            matched_media_id,
            cosine_milli,
        } => {
            assert_eq!(matched_media_id, "first");
            assert!(cosine_milli >= 850, "cosine={cosine_milli}");
        }
        other => panic!("expected near-duplicate, got {other:?}"),
    }
}

#[test]
fn distinct_metadata_is_accepted() {
    let index = index_with(vec![entry(
        "first",
        MediaKind::Unit,
        &"a".repeat(64),
        "ashen ranger stealth scout",
    )]);
    let terms = token_counts("volcanic siege golem heavy tank");
    let decision = evaluate_dedup(
        &index,
        MediaKind::Unit,
        &"b".repeat(64),
        &terms,
        &MediaDedupPolicy::default(),
    );
    assert_eq!(decision, MediaDedupDecision::Accepted);
}

#[test]
fn different_kind_never_near_duplicates() {
    let index = index_with(vec![entry(
        "tex",
        MediaKind::Texture,
        &"a".repeat(64),
        "ashen ranger stealth scout unit",
    )]);
    let terms = token_counts("ashen ranger stealth scout unit");
    let decision = evaluate_dedup(
        &index,
        MediaKind::Unit,
        &"b".repeat(64),
        &terms,
        &MediaDedupPolicy::default(),
    );
    assert_eq!(decision, MediaDedupDecision::Accepted);
}

#[test]
fn search_ranks_by_cosine_and_filters_kind() {
    let index = index_with(vec![
        entry("ranger", MediaKind::Unit, &"a".repeat(64), "ashen ranger stealth scout"),
        entry("golem", MediaKind::Unit, &"b".repeat(64), "volcanic golem siege"),
        entry("tex", MediaKind::Texture, &"c".repeat(64), "ashen ranger texture"),
    ]);
    let hits = search_media_index(&index, "ashen ranger stealth", Some(MediaKind::Unit));
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].media_id, "ranger");
    assert!(hits[0].cosine_milli > 0);

    let all = search_media_index(&index, "ashen ranger", None);
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].media_id, "ranger");
}
