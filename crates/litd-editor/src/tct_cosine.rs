//! Term-count-text (TCT) cosine similarity over ASCII-tokenized text.
//!
//! This is the shared metadata-similarity primitive used by the authoring catalog
//! dedup governance (#800 sec.6) and by media ingest dedup (#795). It reduces a text
//! projection to a bag-of-tokens term-count vector and scores two vectors with cosine
//! similarity, quantized to integer milli-units (0..=1000) so results are exactly
//! reproducible across runs and platforms (no floating-point drift in stored records).
//!
//! Cosine similarity of two term-count vectors is a standard information-retrieval
//! measure: <https://nlp.stanford.edu/IR-book/html/htmledition/dot-products-1.html>.

use std::collections::BTreeMap;

/// A term-count vector: token -> occurrence count. `BTreeMap` keeps the serialized
/// form canonical (sorted keys) so the same text always hashes identically.
pub type TermCounts = BTreeMap<String, u32>;

/// Tokenizes `text` into a lowercase ASCII-alphanumeric bag of tokens and counts them.
///
/// Splitting on every non-alphanumeric character makes the tokenizer punctuation- and
/// case-insensitive so "Ashen-Reach Gate" and "ashen reach gate!" project identically.
pub fn token_counts(text: &str) -> TermCounts {
    let mut counts = TermCounts::new();
    for token in text
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
        .map(|token| token.to_ascii_lowercase())
    {
        *counts.entry(token).or_insert(0) += 1;
    }
    counts
}

/// Cosine similarity of two term-count vectors, quantized to milli-units (0..=1000).
///
/// Returns 0 when either vector is empty (an empty projection is never "similar").
/// The dot product and both norms are computed in `f64` and rounded once at the end,
/// so the only rounding is the final quantization — deterministic for equal inputs.
pub fn cosine_milli(left: &TermCounts, right: &TermCounts) -> u16 {
    let dot = left
        .iter()
        .filter_map(|(term, left_count)| {
            right.get(term).map(|right_count| left_count * right_count)
        })
        .sum::<u32>() as f64;
    let left_norm = left.values().map(|count| count * count).sum::<u32>() as f64;
    let right_norm = right.values().map(|count| count * count).sum::<u32>() as f64;
    if left_norm == 0.0 || right_norm == 0.0 {
        return 0;
    }
    ((dot / (left_norm.sqrt() * right_norm.sqrt())) * 1000.0).round() as u16
}

#[cfg(test)]
#[path = "tct_cosine_tests.rs"]
mod tests;
