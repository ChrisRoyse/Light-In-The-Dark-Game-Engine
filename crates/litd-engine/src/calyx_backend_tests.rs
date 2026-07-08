use crate::calyx_backend::{
    CalyxAccessMode, CalyxBackendContractError, CalyxRuntimeBoundary, engine_calyx_architecture,
    verify_engine_calyx_architecture,
};

#[test]
fn calyx_backend_architecture_pins_hot_path_boundary() {
    let contract = engine_calyx_architecture();
    let readback = verify_engine_calyx_architecture(&contract).unwrap();

    assert_eq!(readback.backend_role_count, 8);
    assert_eq!(readback.hot_path_exclusion_count, 2);
    assert_eq!(
        readback.lowered_only_hot_paths,
        vec!["deterministic_sim_tick", "render_frame"]
    );
    assert!(readback.calyx_source_of_truth.contains("Calyx Aster"));
    assert_eq!(
        readback.transport_readback,
        "rust_in_process_or_loopback_no_cgo"
    );
    println!(
        "issue1114_calyx_backend roles={} hot_path_exclusions={} transport={} source_truth={}",
        readback.backend_role_count,
        readback.hot_path_exclusion_count,
        readback.transport_readback,
        readback.calyx_source_of_truth
    );
}

#[test]
fn calyx_backend_contract_rejects_direct_calyx_in_sim_tick() {
    let mut contract = engine_calyx_architecture();
    let sim_rule = contract
        .boundary_rules
        .iter_mut()
        .find(|rule| rule.boundary == CalyxRuntimeBoundary::DeterministicSimTick)
        .unwrap();
    sim_rule.access_mode = CalyxAccessMode::DirectCalyxBackend;

    match verify_engine_calyx_architecture(&contract) {
        Err(CalyxBackendContractError::Invalid { field, reason }) => {
            assert_eq!(field, "boundary_rules.access_mode");
            assert!(reason.contains("deterministic_sim_tick"));
        }
        other => panic!("expected invalid sim hot-path boundary, got {other:?}"),
    }
}

#[test]
fn calyx_backend_contract_rejects_missing_lowering_valve() {
    let mut contract = engine_calyx_architecture();
    contract
        .boundary_rules
        .retain(|rule| rule.boundary != CalyxRuntimeBoundary::LoweringValve);

    match verify_engine_calyx_architecture(&contract) {
        Err(CalyxBackendContractError::Missing { field, reason }) => {
            assert_eq!(field, "boundary_rules");
            assert!(reason.contains("lowering_valve"));
        }
        other => panic!("expected missing lowering valve, got {other:?}"),
    }
}
