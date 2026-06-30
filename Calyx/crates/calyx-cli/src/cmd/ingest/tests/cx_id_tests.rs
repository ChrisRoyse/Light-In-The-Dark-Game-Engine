use std::fs;

use calyx_core::CxId;
use proptest::prelude::*;

use super::super::store::{ensure_base_exists, open_vault};
use super::support::{panel_with_unregistered_text_slot, test_vault};

#[test]
fn anchor_unknown_cx_fails_as_vault_access_denied() {
    let (root, resolved) = test_vault("anchor-miss", panel_with_unregistered_text_slot());
    let vault = open_vault(&resolved).unwrap();
    let err = ensure_base_exists(&vault, CxId::from_bytes([9; 16])).unwrap_err();
    assert_eq!(err.code(), "CALYX_VAULT_ACCESS_DENIED");
    fs::remove_dir_all(root).ok();
}

proptest! {
    #[test]
    fn cx_id_derivation_is_deterministic(input in ".*") {
        let salt = b"cli-ingest-salt";
        let left = CxId::from_input(input.as_bytes(), 17, salt);
        let right = CxId::from_input(input.as_bytes(), 17, salt);
        prop_assert_eq!(left, right);
    }
}
