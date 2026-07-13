use super::{cosine_milli, token_counts};

#[test]
fn identical_text_scores_full_similarity() {
    let left = token_counts("Ashen Reach citadel gate");
    let right = token_counts("ashen-reach CITADEL gate!");
    assert_eq!(cosine_milli(&left, &right), 1000);
}

#[test]
fn disjoint_text_scores_zero() {
    let left = token_counts("crystal spider mount");
    let right = token_counts("volcanic siege tower");
    assert_eq!(cosine_milli(&left, &right), 0);
}

#[test]
fn empty_projection_scores_zero() {
    let left = token_counts("");
    let right = token_counts("anything");
    assert_eq!(cosine_milli(&left, &right), 0);
    assert!(left.is_empty());
}

#[test]
fn partial_overlap_is_between_bounds() {
    let left = token_counts("ashen reach ranger idle animation");
    let right = token_counts("ashen reach ranger walk animation");
    let score = cosine_milli(&left, &right);
    assert!(score > 0 && score < 1000, "score={score}");
}

#[test]
fn similarity_is_symmetric_and_deterministic() {
    let left = token_counts("dwarven forge hammer prop");
    let right = token_counts("dwarven forge anvil prop");
    assert_eq!(cosine_milli(&left, &right), cosine_milli(&right, &left));
    assert_eq!(cosine_milli(&left, &right), cosine_milli(&left, &right));
}
