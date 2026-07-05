use crate::visual_target_acceptance::{
    ISSUE1147_VISUAL_TARGET_SCHEMA, ISSUE1147_VISUAL_TARGET_SLUG,
    run_issue1147_visual_target_harness,
};

#[test]
fn issue1147_harness_persists_visual_target_readback() {
    let readback = pollster::block_on(run_issue1147_visual_target_harness()).unwrap();
    let report = &readback.json;

    assert_eq!(report["schema"], ISSUE1147_VISUAL_TARGET_SCHEMA);
    assert_eq!(report["issue"], 1147);
    assert_eq!(
        report["readme_reference_readback"]
            .as_array()
            .unwrap()
            .len(),
        4
    );
    assert_eq!(report["happy_path"]["settings"]["width"], 960);
    assert_eq!(report["happy_path"]["settings"]["height"], 540);
    assert_eq!(
        report["happy_path"]["cpu_reference"]["comparison"]["pass"],
        true
    );
    assert_eq!(
        report["happy_path"]["gpu_reference"]["comparison"]["pass"],
        true
    );
    assert_eq!(report["happy_path"]["gpu_reference"]["draw_calls"], 2);
    assert_eq!(
        report["edges"]["blank_visual_target"]["after"]["pass"],
        false
    );
    assert_eq!(
        report["edges"]["invalid_cpu_size"]["after"]["error_code"],
        "LITD-RENDER-REFERENCE-SCENE-INVALID-CONFIG"
    );
    assert_eq!(
        report["edges"]["invalid_gpu_size"]["after"]["error_code"],
        "LITD-RENDER-REFERENCE-SCENE-INVALID-CONFIG"
    );
    assert_eq!(
        report["edges"]["missing_reference_image"]["after"]["error_code"],
        "LITD-REFLECT-SERIALIZATION-FAILED"
    );
    assert_eq!(
        readback.manifest["issue_slug"],
        ISSUE1147_VISUAL_TARGET_SLUG
    );
    assert_eq!(readback.manifest["report_sha256"], readback.sha256);

    println!(
        "ISSUE1147_FSV_REPORT_READBACK path={} bytes={} sha256={} cpu_bmp_sha256={} gpu_bmp_sha256={} gpu_draw_calls={}",
        readback.path.display(),
        readback.bytes.len(),
        readback.sha256,
        report["happy_path"]["cpu_reference"]["bmp_readback"]["sha256"],
        report["happy_path"]["gpu_reference"]["bmp_readback"]["sha256"],
        report["happy_path"]["gpu_reference"]["draw_calls"],
    );
}
