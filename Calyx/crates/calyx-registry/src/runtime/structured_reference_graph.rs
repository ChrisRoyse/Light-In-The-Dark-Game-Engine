use std::collections::{BTreeMap, BTreeSet};

use calyx_core::{
    CALYX_RECORD_SCHEMA_VIOLATION, CalyxError, CxId, Input, Lens, LensId, Modality, Result,
    SlotShape, SlotVector, StructuredValue, content_address, decode_structured_record,
};
use calyx_mincut::betweenness;
use calyx_paths::AssocGraph;
use serde::{Deserialize, Serialize};

use crate::frozen::{FrozenLensContract, LensDType, NormPolicy, sha256_digest};
use crate::lens::ensure_input_modality;

const SIGNATURE_DIM: u32 = 4;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ReferenceGraphEdge {
    pub src: String,
    pub dst: String,
    pub weight: f32,
}

#[derive(Clone, Debug)]
pub struct ReferenceGraphLens {
    id: LensId,
    entity_field: String,
    relation_fields: Vec<String>,
    edges: Vec<ReferenceGraphEdge>,
    graph: AssocGraph,
    betweenness: BTreeMap<CxId, f64>,
    contract: FrozenLensContract,
}

impl ReferenceGraphLens {
    pub fn new(
        name: impl Into<String>,
        entity_field: impl Into<String>,
        relation_fields: impl IntoIterator<Item = impl Into<String>>,
        edges: impl IntoIterator<Item = ReferenceGraphEdge>,
    ) -> Result<Self> {
        let name = name.into();
        let entity_field = entity_field.into();
        validate_field_name(&entity_field, "entity")?;
        let relation_fields = validate_relation_fields(relation_fields)?;
        let edges = validate_edges(edges)?;
        let graph = build_graph(&edges)?;
        let betweenness = betweenness(&graph).map_err(|err| {
            CalyxError::lens_frozen_violation(format!(
                "structured reference graph betweenness failed: {err}"
            ))
        })?;
        let contract = FrozenLensContract::new(
            name,
            sha256_digest(&[
                b"structured-reference-graph-v1",
                entity_field.as_bytes(),
                relation_fields.join("\u{1f}").as_bytes(),
                edges_fingerprint(&edges).as_bytes(),
            ]),
            sha256_digest(&[b"structured-reference-graph-data-oblivious"]),
            SlotShape::Dense(SIGNATURE_DIM),
            Modality::Structured,
            LensDType::F32,
            NormPolicy::Finite,
        );
        Ok(Self {
            id: contract.lens_id(),
            entity_field,
            relation_fields,
            edges,
            graph,
            betweenness,
            contract,
        })
    }

    pub fn contract(&self) -> &FrozenLensContract {
        &self.contract
    }

    pub fn entity_field(&self) -> &str {
        &self.entity_field
    }

    pub fn relation_fields(&self) -> &[String] {
        &self.relation_fields
    }

    pub fn edges(&self) -> &[ReferenceGraphEdge] {
        &self.edges
    }

    pub fn signature_for_entity(&self, entity: &str) -> Result<Vec<f32>> {
        let entity_id = graph_node_id(entity);
        let node_index = self.graph.require_node_index(entity_id).map_err(|_| {
            schema_error(format!(
                "structured reference graph entity {entity} is not present in frozen graph"
            ))
        })?;
        let denominator = (self.graph.node_count().saturating_sub(1)).max(1) as f32;
        let out_degree = self.graph.out_degree(entity_id).map_err(|err| {
            CalyxError::lens_frozen_violation(format!(
                "structured reference graph out-degree failed: {err}"
            ))
        })? as f32;
        let in_degree = self.graph.in_degree(entity_id).map_err(|err| {
            CalyxError::lens_frozen_violation(format!(
                "structured reference graph in-degree failed: {err}"
            ))
        })? as f32;
        let mut adjacent = BTreeSet::new();
        for edge in self.graph.out_edges_by_index(node_index) {
            adjacent.insert(edge.dst);
        }
        for edge in self.graph.incoming_edges_by_index(node_index) {
            adjacent.insert(edge.src);
        }
        let betweenness = self
            .betweenness
            .get(&entity_id)
            .copied()
            .unwrap_or_default() as f32;
        Ok(vec![
            out_degree / denominator,
            in_degree / denominator,
            adjacent.len() as f32 / denominator,
            betweenness,
        ])
    }
}

impl Lens for ReferenceGraphLens {
    fn id(&self) -> LensId {
        self.id
    }

    fn shape(&self) -> SlotShape {
        SlotShape::Dense(SIGNATURE_DIM)
    }

    fn modality(&self) -> Modality {
        Modality::Structured
    }

    fn measure(&self, input: &Input) -> Result<SlotVector> {
        ensure_input_modality(self, input)?;
        let record = decode_structured_record(&input.bytes)?;
        let entity_value = record.fields.get(&self.entity_field).ok_or_else(|| {
            schema_error(format!(
                "structured reference graph entity field {} is missing",
                self.entity_field
            ))
        })?;
        let entity = reference_value(entity_value, &self.entity_field)?;
        let entity_id = graph_node_id(&entity);
        self.graph.require_node_index(entity_id).map_err(|_| {
            schema_error(format!(
                "structured reference graph entity {entity} is not present in frozen graph"
            ))
        })?;
        for field in &self.relation_fields {
            let relation_value = record.fields.get(field).ok_or_else(|| {
                schema_error(format!(
                    "structured reference graph relation field {field} is missing"
                ))
            })?;
            let target = reference_value(relation_value, field)?;
            let target_id = graph_node_id(&target);
            let target_index = self.graph.require_node_index(target_id).map_err(|_| {
                schema_error(format!(
                    "structured reference graph relation {field} target {target} is not present in frozen graph"
                ))
            })?;
            let entity_index = self.graph.require_node_index(entity_id).map_err(|err| {
                CalyxError::lens_frozen_violation(format!(
                    "structured reference graph entity index failed: {err}"
                ))
            })?;
            if !self
                .graph
                .out_edges_by_index(entity_index)
                .iter()
                .any(|edge| edge.dst == target_index)
            {
                return Err(schema_error(format!(
                    "structured reference graph relation {entity}->{target} is not in frozen graph"
                )));
            }
        }
        let data = self.signature_for_entity(&entity)?;
        Ok(SlotVector::Dense {
            dim: SIGNATURE_DIM,
            data,
        })
    }
}

fn validate_relation_fields(
    fields: impl IntoIterator<Item = impl Into<String>>,
) -> Result<Vec<String>> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for field in fields {
        let field = field.into();
        validate_field_name(&field, "relation")?;
        if !seen.insert(field.clone()) {
            return Err(CalyxError::lens_frozen_violation(format!(
                "structured reference graph relation field {field} is duplicated"
            )));
        }
        out.push(field);
    }
    if out.is_empty() {
        return Err(CalyxError::lens_frozen_violation(
            "structured reference graph requires at least one relation field",
        ));
    }
    Ok(out)
}

fn validate_edges(
    edges: impl IntoIterator<Item = ReferenceGraphEdge>,
) -> Result<Vec<ReferenceGraphEdge>> {
    let edges = edges.into_iter().collect::<Vec<_>>();
    if edges.is_empty() {
        return Err(CalyxError::lens_frozen_violation(
            "structured reference graph requires at least one edge",
        ));
    }
    for edge in &edges {
        validate_node_label(&edge.src, "edge src")?;
        validate_node_label(&edge.dst, "edge dst")?;
        if !edge.weight.is_finite() || !(0.0..=1.0).contains(&edge.weight) {
            return Err(CalyxError::lens_frozen_violation(format!(
                "structured reference graph edge {}->{} weight must be finite in [0,1]",
                edge.src, edge.dst
            )));
        }
    }
    Ok(edges)
}

fn build_graph(edges: &[ReferenceGraphEdge]) -> Result<AssocGraph> {
    let mut nodes = BTreeSet::new();
    for edge in edges {
        nodes.insert(edge.src.clone());
        nodes.insert(edge.dst.clone());
    }
    let mut builder = AssocGraph::builder();
    for node in nodes {
        builder
            .add_node(graph_node_id(&node), 1.0)
            .map_err(|err| CalyxError::lens_frozen_violation(format!("{err}")))?;
    }
    for edge in edges {
        builder
            .add_edge(
                graph_node_id(&edge.src),
                graph_node_id(&edge.dst),
                edge.weight,
            )
            .map_err(|err| CalyxError::lens_frozen_violation(format!("{err}")))?;
    }
    Ok(builder.build())
}

fn reference_value(value: &StructuredValue, field: &str) -> Result<String> {
    match value {
        StructuredValue::Text(value) => {
            if value.trim().is_empty() {
                return Err(schema_error(format!(
                    "structured reference graph field {field} is empty"
                )));
            }
            Ok(value.clone())
        }
        StructuredValue::Bool(value) => Ok(value.to_string()),
        StructuredValue::I64(value) => Ok(value.to_string()),
        StructuredValue::U64(value) => Ok(value.to_string()),
        _ => Err(schema_error(format!(
            "structured reference graph field {field} is not a supported reference value"
        ))),
    }
}

fn validate_field_name(field: &str, kind: &str) -> Result<()> {
    if field.trim().is_empty() {
        return Err(schema_error(format!(
            "structured reference graph {kind} field name is empty"
        )));
    }
    Ok(())
}

fn validate_node_label(label: &str, kind: &str) -> Result<()> {
    if label.trim().is_empty() {
        return Err(CalyxError::lens_frozen_violation(format!(
            "structured reference graph {kind} label is empty"
        )));
    }
    Ok(())
}

fn graph_node_id(label: &str) -> CxId {
    CxId::from_bytes(content_address([
        b"structured-reference-graph-node",
        label.as_bytes(),
    ]))
}

fn edges_fingerprint(edges: &[ReferenceGraphEdge]) -> String {
    edges
        .iter()
        .map(|edge| format!("{}>{}:{:e}", edge.src, edge.dst, edge.weight))
        .collect::<Vec<_>>()
        .join("\u{1f}")
}

fn schema_error(message: impl Into<String>) -> CalyxError {
    CalyxError {
        code: CALYX_RECORD_SCHEMA_VIOLATION,
        message: message.into(),
        remediation: "measure a structured record whose foreign-key fields are present in the frozen reference graph",
    }
}
