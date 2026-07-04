use calyx_core::{CalyxError, Slot};
use calyx_registry::LensRuntime;

use super::super::template_store;
use crate::error::CliError;
use crate::lens_commands::support::runtime_name;

pub(super) fn warm_prime_error(
    lens: &template_store::TemplateLensRef,
    spec_name: &str,
    runtime: &LensRuntime,
    error: CalyxError,
) -> CliError {
    CliError::from(CalyxError::lens_unreachable(format!(
        "panel warm prime failed key={} lens={} spec_name={} runtime={} runtime_detail={} \
         modality={:?} shape={:?} placement={:?}; cause_code={}; cause={}",
        lens.slot_key,
        lens.lens_id,
        spec_name,
        runtime_name(runtime),
        runtime_detail(runtime),
        lens.modality,
        lens.shape,
        lens.placement,
        error.code,
        error.message
    )))
}

pub(super) fn warm_prime_cli_error(
    lens: &template_store::TemplateLensRef,
    spec_name: &str,
    runtime: &LensRuntime,
    error: CliError,
) -> CliError {
    CliError::from(CalyxError::lens_unreachable(format!(
        "panel warm prime failed key={} lens={} spec_name={} runtime={} runtime_detail={} \
         modality={:?} shape={:?} placement={:?}; cause_code={}; cause={}",
        lens.slot_key,
        lens.lens_id,
        spec_name,
        runtime_name(runtime),
        runtime_detail(runtime),
        lens.modality,
        lens.shape,
        lens.placement,
        error.code(),
        error.message()
    )))
}
pub(super) fn warm_error(
    slot: &Slot,
    spec_name: &str,
    runtime: &LensRuntime,
    error: CalyxError,
) -> CliError {
    CliError::from(CalyxError {
        code: error.code,
        message: warm_error_message(slot, spec_name, runtime, error.code, &error.message),
        remediation: error.remediation,
    })
}

pub(super) fn warm_cli_error(
    slot: &Slot,
    spec_name: &str,
    runtime: &LensRuntime,
    error: CliError,
) -> CliError {
    CliError::from(CalyxError {
        code: error.code(),
        message: warm_error_message(slot, spec_name, runtime, error.code(), error.message()),
        remediation: error.remediation(),
    })
}

fn warm_error_message(
    slot: &Slot,
    spec_name: &str,
    runtime: &LensRuntime,
    code: &str,
    message: &str,
) -> String {
    format!(
        "panel warm failed slot={} key={} lens={} spec_name={} runtime={} runtime_detail={} modality={:?} shape={:?} placement={:?}; cause_code={code}; cause={message}",
        slot.slot_id.get(),
        slot.slot_key.key(),
        slot.lens_id,
        spec_name,
        runtime_name(runtime),
        runtime_detail(runtime),
        slot.modality,
        slot.shape,
        slot.resource.placement,
    )
}

pub(super) fn runtime_detail(runtime: &LensRuntime) -> String {
    match runtime {
        LensRuntime::Algorithmic { kind } => kind.clone(),
        LensRuntime::StructuredScalarField { field, .. } => {
            format!("structured-scalar-field;field={field}")
        }
        LensRuntime::StructuredCategoricalOneHot { field, .. } => {
            format!("structured-categorical-one-hot;field={field}")
        }
        LensRuntime::StructuredOrdinal { field, .. } => {
            format!("structured-ordinal;field={field}")
        }
        LensRuntime::StructuredBoolean { field } => {
            format!("structured-boolean;field={field}")
        }
        LensRuntime::StructuredRecordVector { fields } => {
            format!("structured-record-vector;fields={}", fields.len())
        }
        LensRuntime::StructuredHashedFeature { field, dim, .. } => {
            format!("structured-hashed-feature;field={field};dim={dim}")
        }
        LensRuntime::StructuredReferenceGraph {
            entity_field,
            edges,
            ..
        } => {
            format!(
                "structured-reference-graph;entity_field={entity_field};edges={}",
                edges.len()
            )
        }
        LensRuntime::StructuredSetBag {
            fields,
            vocabulary,
            ..
        } => {
            format!(
                "structured-set-bag;fields={};vocabulary={}",
                fields.len(),
                vocabulary.len()
            )
        }
        LensRuntime::StructuredDerivedFeature { formula } => {
            format!("structured-derived-feature;formula={formula:?}")
        }
        LensRuntime::StructuredTemporalRecency { config } => {
            format!("structured-temporal-recency;config={config:?}")
        }
        LensRuntime::StructuredTemporalPeriodic { config } => {
            format!("structured-temporal-periodic;config={config:?}")
        }
        LensRuntime::StructuredTemporalPositional { config } => {
            format!("structured-temporal-positional;config={config:?}")
        }
        LensRuntime::TeiHttp { endpoint } => endpoint.clone(),
        LensRuntime::CandleLocal {
            model_id,
            dtype,
            pooling,
            ..
        } => format!("{model_id};dtype={dtype};pooling={pooling}"),
        LensRuntime::Onnx { model_id, .. }
        | LensRuntime::OnnxColbert { model_id, .. }
        | LensRuntime::FastembedSparse { model_id, .. }
        | LensRuntime::FastembedReranker { model_id, .. } => model_id.clone(),
        LensRuntime::FastembedBgem3 {
            model_id, output, ..
        } => format!("{model_id};output={output:?}"),
        LensRuntime::FastembedQwen3 {
            model_id, dtype, ..
        } => format!("{model_id};dtype={dtype}"),
        LensRuntime::StaticLookup {
            embeddings_file,
            tokenizer,
            ..
        } => format!(
            "embeddings={};tokenizer={}",
            embeddings_file.display(),
            tokenizer.display()
        ),
        LensRuntime::CommissionedEntityEmbedding {
            embeddings_file,
            entity_vocab,
            ..
        } => format!(
            "embeddings={};entity_vocab={}",
            embeddings_file.display(),
            entity_vocab.display()
        ),
        LensRuntime::MultimodalAdapter {
            axis,
            model_id,
            adapter_config,
            ..
        } => format!(
            "axis={axis};model_id={model_id};adapter_config={}",
            adapter_config
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_else(|| "missing".to_string())
        ),
        LensRuntime::ExternalCmd { cmd, args } => format!("{cmd} {}", args.join(" ")),
    }
}
