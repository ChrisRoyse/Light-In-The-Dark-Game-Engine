use egui::{Color32, Pos2, Rect, RichText, Stroke, StrokeKind, Vec2};
use litd_editor::asset_scene::{EditorAssetSceneReport, EditorWorldMapReport};

use super::main_editor_frame::{fixed_panel, panel_width};
use super::*;

const REQUIRED_SCENE_ID: &str = "litd.asset.composition.stylized_nature_ed11_v1";
const REQUIRED_MAP_KIND: &str = "composition.stylized_nature_ed11_v1";

#[derive(Debug, Clone)]
pub(super) struct EditorMinimapModel {
    source_id: String,
    source_path: String,
    map: EditorWorldMapReport,
}

impl EditorMinimapModel {
    pub(super) fn from_scene_report(report: &EditorAssetSceneReport) -> Result<Self, EngineError> {
        if report.product_id != REQUIRED_SCENE_ID {
            return invalid_shell_runtime(
                "minimap.scene_id",
                format!(
                    "minimap requires {REQUIRED_SCENE_ID}; got {}",
                    report.product_id
                ),
            );
        }
        if report.world_map.source_kind != REQUIRED_MAP_KIND {
            return invalid_shell_runtime(
                "minimap.source_kind",
                format!(
                    "minimap requires map kind {REQUIRED_MAP_KIND}; got {}",
                    report.world_map.source_kind
                ),
            );
        }
        if report.world_map.areas.is_empty() || report.world_map.points.is_empty() {
            return invalid_shell_runtime(
                "minimap.features",
                "minimap scene profile has no authored areas or placement points",
            );
        }
        Ok(Self {
            source_id: report.product_id.clone(),
            source_path: report.source_relative_path.clone(),
            map: report.world_map.clone(),
        })
    }

    pub(super) fn source_id(&self) -> &str {
        &self.source_id
    }

    pub(super) fn source_path(&self) -> &str {
        &self.source_path
    }

    pub(super) fn source_kind(&self) -> &str {
        &self.map.source_kind
    }

    pub(super) fn world_bounds_summary(&self) -> String {
        format!(
            "{:.1},{:.1}->{:.1},{:.1}",
            self.map.bounds_min[0],
            self.map.bounds_min[1],
            self.map.bounds_max[0],
            self.map.bounds_max[1]
        )
    }

    pub(super) fn feature_count(&self) -> usize {
        self.map.feature_count()
    }

    pub(super) fn area_count(&self) -> usize {
        self.map.areas.len()
    }

    pub(super) fn marker_count(&self) -> usize {
        self.map.points.len()
    }

    pub(super) fn ring_count(&self) -> usize {
        self.map.rings.len()
    }
}

impl EditorShellRuntime {
    pub(super) fn show_minimap(&mut self, ctx: &egui::Context) {
        let Some(rect) = self.panel_rect(DockPanelKind::Minimap) else {
            return;
        };
        fixed_panel(ctx, "editor.minimap", rect, 3, |ui| {
            ui.label(RichText::new("World Map").color(TEXT).strong());
            let (map_rect, _) = ui.allocate_exact_size(
                egui::vec2(panel_width(ui), (ui.available_height() - 4.0).max(64.0)),
                egui::Sense::hover(),
            );
            let camera = self.plan.viewport.camera;
            let viewport_aspect = (self.plan.viewport.rect_px.size().x
                / self.plan.viewport.rect_px.size().y)
                .max(0.1);
            draw_scene_minimap(
                ui,
                map_rect,
                &self.minimap,
                [camera.target_world.x, camera.target_world.z],
                camera.distance,
                viewport_aspect,
            );
        });
    }
}

fn draw_scene_minimap(
    ui: &mut egui::Ui,
    rect: Rect,
    model: &EditorMinimapModel,
    camera_target_xz: [f32; 2],
    camera_distance: f32,
    viewport_aspect: f32,
) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 2, Color32::from_rgb(8, 11, 16));
    painter.rect_stroke(rect, 2, Stroke::new(1.0, GOLD), StrokeKind::Inside);
    let plot = rect.shrink(8.0);
    if plot.width() <= 1.0 || plot.height() <= 1.0 {
        return;
    }
    let projection = MapProjection::new(&model.map, plot);

    let outline = model
        .map
        .outline
        .iter()
        .map(|point| projection.project(*point))
        .collect::<Vec<_>>();
    painter.add(egui::Shape::convex_polygon(
        outline,
        Color32::from_rgb(58, 77, 82),
        Stroke::new(1.0, Color32::from_rgb(111, 116, 100)),
    ));

    for area in &model.map.areas {
        let points = area
            .points
            .iter()
            .map(|point| projection.project(*point))
            .collect::<Vec<_>>();
        let (fill, stroke) = area_style(&area.kind);
        painter.add(egui::Shape::convex_polygon(points, fill, stroke));
    }

    for point in &model.map.points {
        let radius = (point.radius * projection.scale * 0.38).clamp(2.0, 6.0);
        painter.circle_filled(
            projection.project(point.world_xz),
            radius,
            marker_color(&point.kind),
        );
    }

    for ring in &model.map.rings {
        painter.circle_stroke(
            projection.project(ring.center_xz),
            projection.length(ring.radius).max(2.0),
            Stroke::new(2.0, GOLD),
        );
    }

    let view_half_y = (camera_distance * 0.16).clamp(16.0, 54.0);
    let view_half_x = (view_half_y * viewport_aspect).clamp(20.0, 72.0);
    let viewport_points = [
        [
            camera_target_xz[0] - view_half_x,
            camera_target_xz[1] - view_half_y,
        ],
        [
            camera_target_xz[0] + view_half_x,
            camera_target_xz[1] - view_half_y,
        ],
        [
            camera_target_xz[0] + view_half_x,
            camera_target_xz[1] + view_half_y,
        ],
        [
            camera_target_xz[0] - view_half_x,
            camera_target_xz[1] + view_half_y,
        ],
    ]
    .into_iter()
    .map(|point| projection.project(point))
    .collect::<Vec<_>>();
    painter.add(egui::Shape::closed_line(
        viewport_points,
        Stroke::new(2.0, GOLD),
    ));
}

fn area_style(kind: &str) -> (Color32, Stroke) {
    match kind {
        "path" => (
            Color32::from_rgba_unmultiplied(148, 118, 76, 190),
            Stroke::new(0.8, Color32::from_rgb(94, 78, 48)),
        ),
        "rift_blue" => (
            Color32::from_rgba_unmultiplied(36, 170, 245, 210),
            Stroke::new(0.8, Color32::from_rgb(54, 184, 255)),
        ),
        "rift_lava" => (
            Color32::from_rgba_unmultiplied(244, 96, 43, 210),
            Stroke::new(0.8, Color32::from_rgb(255, 142, 73)),
        ),
        _ => (
            Color32::from_rgba_unmultiplied(94, 108, 96, 160),
            Stroke::new(0.8, Color32::from_rgb(120, 128, 112)),
        ),
    }
}

fn marker_color(kind: &str) -> Color32 {
    match kind {
        "tree" => Color32::from_rgb(68, 150, 88),
        "rock" => Color32::from_rgb(150, 154, 148),
        "mushroom" => Color32::from_rgb(226, 108, 112),
        "plant" => Color32::from_rgb(86, 208, 151),
        "structure" => Color32::from_rgb(198, 170, 122),
        "foundation" => Color32::from_rgb(118, 118, 132),
        "wall" => Color32::from_rgb(160, 148, 128),
        "tower" => Color32::from_rgb(192, 170, 148),
        "roof" => Color32::from_rgb(152, 74, 62),
        "stair" => Color32::from_rgb(144, 134, 118),
        "prop" => Color32::from_rgb(150, 128, 104),
        "debris" => Color32::from_rgb(126, 111, 92),
        _ => Color32::from_rgb(184, 151, 92),
    }
}

struct MapProjection {
    min: [f32; 2],
    max_z: f32,
    origin: Pos2,
    scale: f32,
}

impl MapProjection {
    fn new(map: &EditorWorldMapReport, rect: Rect) -> Self {
        let world_width = map.bounds_max[0] - map.bounds_min[0];
        let world_height = map.bounds_max[1] - map.bounds_min[1];
        let scale = (rect.width() / world_width).min(rect.height() / world_height);
        let map_size = Vec2::new(world_width * scale, world_height * scale);
        let origin = rect.center() - map_size * 0.5;
        Self {
            min: map.bounds_min,
            max_z: map.bounds_max[1],
            origin,
            scale,
        }
    }

    fn project(&self, point: [f32; 2]) -> Pos2 {
        Pos2::new(
            self.origin.x + (point[0] - self.min[0]) * self.scale,
            self.origin.y + (self.max_z - point[1]) * self.scale,
        )
    }

    fn length(&self, world_length: f32) -> f32 {
        world_length * self.scale
    }
}
