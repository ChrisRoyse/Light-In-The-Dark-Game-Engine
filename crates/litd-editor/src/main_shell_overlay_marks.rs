use litd_editor::shell::{DockPanelKind, EditorShellPlan};
use litd_engine::{
    EngineError,
    math::Vec2,
    render::{
        OverlayRect,
        ui::{UiRect, UiRenderSettings},
    },
};

use super::{
    ModeTabRect,
    main_shell_overlay_text::{add_text, add_text_centered},
    required_panel,
};

pub(super) fn build_overlay_rects(
    plan: &EditorShellPlan,
    mode_tabs: &[ModeTabRect],
) -> Result<Vec<OverlayRect>, EngineError> {
    let mut rects = Vec::new();
    add_rect(
        &mut rects,
        whole_surface(plan.settings),
        [0.025, 0.035, 0.055, 1.0],
    )?;
    add_rect(
        &mut rects,
        plan.viewport.rect_px,
        [0.055, 0.105, 0.135, 1.0],
    )?;
    add_viewport_marks(&mut rects, plan.viewport.rect_px)?;
    for panel in &plan.dock_panels {
        add_panel(&mut rects, panel.rect_px, panel_color(panel.kind))?;
    }
    for tab in mode_tabs {
        let color = if tab.mode == plan.active_mode {
            [0.76, 0.54, 0.22, 0.96]
        } else {
            [0.13, 0.16, 0.23, 0.95]
        };
        add_rect(&mut rects, inset(tab.rect, 3.0)?, color)?;
    }
    add_playtest_button(
        &mut rects,
        required_panel(plan, DockPanelKind::TopModeBar)?.rect_px,
    )?;
    add_hierarchy_marks(
        &mut rects,
        required_panel(plan, DockPanelKind::LeftHierarchy)?.rect_px,
    )?;
    add_inspector_marks(
        &mut rects,
        required_panel(plan, DockPanelKind::RightInspector)?.rect_px,
    )?;
    add_content_tiles(
        &mut rects,
        required_panel(plan, DockPanelKind::ContentBrowser)?.rect_px,
    )?;
    add_minimap_marks(
        &mut rects,
        required_panel(plan, DockPanelKind::Minimap)?.rect_px,
    )?;
    add_status_marks(
        &mut rects,
        required_panel(plan, DockPanelKind::StatusStrip)?.rect_px,
    )?;
    add_labels(&mut rects, plan, mode_tabs)?;
    Ok(rects)
}

pub(super) fn build_mode_tab_rects(
    plan: &EditorShellPlan,
) -> Result<Vec<ModeTabRect>, EngineError> {
    let top = required_panel(plan, DockPanelKind::TopModeBar)?.rect_px;
    let width = top.size().x;
    let brand_width = width * 0.19;
    let playtest_width = width * 0.18;
    let tab_start = top.min.x + brand_width;
    let tab_end = top.max.x - playtest_width;
    let tab_width = (tab_end - tab_start) / plan.mode_tabs.len() as f32;
    plan.mode_tabs
        .iter()
        .enumerate()
        .map(|(index, mode)| {
            let min = Vec2::new(
                tab_start + index as f32 * tab_width,
                top.min.y + top.size().y * 0.08,
            );
            let max = Vec2::new(min.x + tab_width, top.max.y - top.size().y * 0.08);
            Ok(ModeTabRect {
                mode: *mode,
                rect: UiRect::new(min, max)?,
            })
        })
        .collect()
}

fn add_panel(
    rects: &mut Vec<OverlayRect>,
    rect: UiRect,
    color: [f32; 4],
) -> Result<(), EngineError> {
    add_rect(rects, rect, color)?;
    add_border(rects, rect, [0.78, 0.61, 0.33, 0.88], 2.0)
}

fn add_viewport_marks(rects: &mut Vec<OverlayRect>, rect: UiRect) -> Result<(), EngineError> {
    add_rect(
        rects,
        relative_rect(rect, [0.12, 0.16], [0.88, 0.2])?,
        [0.11, 0.18, 0.21, 0.65],
    )?;
    add_rect(
        rects,
        relative_rect(rect, [0.2, 0.58], [0.64, 0.66])?,
        [0.48, 0.36, 0.18, 0.45],
    )?;
    add_rect(
        rects,
        relative_rect(rect, [0.56, 0.44], [0.78, 0.5])?,
        [0.95, 0.72, 0.26, 0.72],
    )?;
    add_rect(
        rects,
        relative_rect(rect, [0.52, 0.5], [0.72, 0.54])?,
        [0.95, 0.72, 0.26, 0.52],
    )?;
    add_rect(
        rects,
        relative_rect(rect, [0.18, 0.74], [0.84, 0.78])?,
        [0.06, 0.17, 0.23, 0.7],
    )
}

fn add_playtest_button(rects: &mut Vec<OverlayRect>, top: UiRect) -> Result<(), EngineError> {
    add_rect(
        rects,
        relative_rect(top, [0.84, 0.15], [0.96, 0.85])?,
        [0.79, 0.58, 0.25, 0.96],
    )?;
    add_rect(
        rects,
        relative_rect(top, [0.965, 0.2], [0.992, 0.8])?,
        [0.12, 0.16, 0.24, 0.96],
    )
}

fn add_hierarchy_marks(rects: &mut Vec<OverlayRect>, left: UiRect) -> Result<(), EngineError> {
    add_rect(
        rects,
        relative_rect(left, [0.04, 0.03], [0.96, 0.06])?,
        [0.72, 0.55, 0.26, 0.32],
    )?;
    for index in 0..7 {
        let y = 0.11 + index as f32 * 0.055;
        add_rect(
            rects,
            relative_rect(left, [0.09, y], [0.62, y + 0.025])?,
            [0.76, 0.82, 0.78, 0.42],
        )?;
    }
    add_rect(
        rects,
        relative_rect(left, [0.0, 0.62], [1.0, 0.9])?,
        [0.08, 0.105, 0.15, 0.98],
    )
}

fn add_inspector_marks(rects: &mut Vec<OverlayRect>, right: UiRect) -> Result<(), EngineError> {
    add_rect(
        rects,
        relative_rect(right, [0.06, 0.04], [0.7, 0.07])?,
        [0.95, 0.9, 0.72, 0.72],
    )?;
    for index in 0..5 {
        let y = 0.12 + index as f32 * 0.075;
        add_rect(
            rects,
            relative_rect(right, [0.08, y], [0.92, y + 0.026])?,
            [0.74, 0.56, 0.25, 0.58],
        )?;
    }
    add_rect(
        rects,
        relative_rect(right, [0.07, 0.45], [0.93, 0.58])?,
        [0.16, 0.19, 0.18, 0.95],
    )
}

fn add_content_tiles(rects: &mut Vec<OverlayRect>, content: UiRect) -> Result<(), EngineError> {
    for index in 0..6 {
        let x = 0.03 + index as f32 * 0.09;
        add_rect(
            rects,
            relative_rect(content, [x, 0.2], [x + 0.06, 0.72])?,
            [0.13, 0.15, 0.19, 0.98],
        )?;
    }
    add_rect(
        rects,
        relative_rect(content, [0.97, 0.12], [0.985, 0.88])?,
        [0.8, 0.63, 0.34, 0.86],
    )
}

fn add_minimap_marks(rects: &mut Vec<OverlayRect>, minimap: UiRect) -> Result<(), EngineError> {
    add_rect(rects, inset(minimap, 8.0)?, [0.06, 0.12, 0.14, 1.0])?;
    add_rect(
        rects,
        relative_rect(minimap, [0.2, 0.28], [0.76, 0.62])?,
        [0.52, 0.42, 0.22, 0.75],
    )?;
    add_border(
        rects,
        relative_rect(minimap, [0.28, 0.36], [0.7, 0.62])?,
        [0.96, 0.76, 0.32, 0.95],
        2.0,
    )
}

fn add_status_marks(rects: &mut Vec<OverlayRect>, status: UiRect) -> Result<(), EngineError> {
    add_rect(
        rects,
        relative_rect(status, [0.02, 0.28], [0.2, 0.68])?,
        [0.7, 0.76, 0.7, 0.58],
    )?;
    add_rect(
        rects,
        relative_rect(status, [0.23, 0.28], [0.32, 0.68])?,
        [0.18, 0.68, 0.32, 0.86],
    )?;
    add_rect(
        rects,
        relative_rect(status, [0.84, 0.28], [0.97, 0.68])?,
        [0.7, 0.76, 0.7, 0.58],
    )
}

fn add_labels(
    rects: &mut Vec<OverlayRect>,
    plan: &EditorShellPlan,
    mode_tabs: &[ModeTabRect],
) -> Result<(), EngineError> {
    let text = [0.92, 0.88, 0.76, 0.98];
    let gold = [0.95, 0.73, 0.34, 0.98];
    let top = required_panel(plan, DockPanelKind::TopModeBar)?.rect_px;
    add_text(
        rects,
        top.min + Vec2::new(16.0, 22.0),
        "LIGHT IN THE DARK",
        3.0,
        gold,
    )?;
    for tab in mode_tabs {
        add_text_centered(rects, tab.rect, tab.mode.label(), 4.0, text)?;
    }
    add_text_centered(
        rects,
        relative_rect(top, [0.84, 0.15], [0.96, 0.85])?,
        "PLAYTEST",
        4.0,
        text,
    )?;

    let left = required_panel(plan, DockPanelKind::LeftHierarchy)?.rect_px;
    add_text(rects, left.min + Vec2::new(16.0, 18.0), "WORLD", 3.0, gold)?;
    add_text(
        rects,
        left.min + Vec2::new(36.0, 84.0),
        "ENVIRONMENT",
        3.0,
        text,
    )?;
    add_text(
        rects,
        left.min + Vec2::new(56.0, 136.0),
        "TERRAIN",
        3.0,
        text,
    )?;
    add_text(
        rects,
        left.min + Vec2::new(56.0, 188.0),
        "DOODADS",
        3.0,
        text,
    )?;
    add_text(rects, left.min + Vec2::new(56.0, 240.0), "UNITS", 3.0, text)?;
    add_text(
        rects,
        left.min + Vec2::new(16.0, left.size().y * 0.64),
        "AI CO-AUTHOR",
        3.0,
        gold,
    )?;

    let right = required_panel(plan, DockPanelKind::RightInspector)?.rect_px;
    add_text(
        rects,
        right.min + Vec2::new(20.0, 22.0),
        &plan.active_inspector.title,
        3.0,
        gold,
    )?;
    add_text(
        rects,
        right.min + Vec2::new(24.0, 86.0),
        "BRUSH RADIUS",
        2.0,
        text,
    )?;
    add_text(
        rects,
        right.min + Vec2::new(24.0, 156.0),
        "FALLOFF",
        2.0,
        text,
    )?;
    add_text(
        rects,
        right.min + Vec2::new(24.0, 226.0),
        "PLACEMENT",
        2.0,
        text,
    )?;

    let content = required_panel(plan, DockPanelKind::ContentBrowser)?.rect_px;
    add_text(
        rects,
        content.min + Vec2::new(16.0, 16.0),
        "CONTENT BROWSER",
        3.0,
        gold,
    )?;
    let minimap = required_panel(plan, DockPanelKind::Minimap)?.rect_px;
    add_text(
        rects,
        minimap.min + Vec2::new(16.0, 18.0),
        "WORLD MAP",
        2.0,
        gold,
    )?;
    let status = required_panel(plan, DockPanelKind::StatusStrip)?.rect_px;
    add_text(
        rects,
        status.min + Vec2::new(18.0, 12.0),
        "SAVED STATE",
        2.0,
        text,
    )?;
    add_text(
        rects,
        status.min + Vec2::new(status.size().x * 0.22, 12.0),
        "NO ERRORS",
        2.0,
        [0.35, 0.9, 0.5, 0.98],
    )?;
    add_text(
        rects,
        status.min + Vec2::new(status.size().x * 0.84, 12.0),
        "FPS 60",
        2.0,
        text,
    )
}

fn whole_surface(settings: UiRenderSettings) -> UiRect {
    UiRect {
        min: Vec2::ZERO,
        max: Vec2::new(
            settings.viewport_width as f32,
            settings.viewport_height as f32,
        ),
    }
}

fn panel_color(kind: DockPanelKind) -> [f32; 4] {
    match kind {
        DockPanelKind::TopModeBar => [0.035, 0.045, 0.07, 0.98],
        DockPanelKind::LeftHierarchy => [0.04, 0.055, 0.08, 0.96],
        DockPanelKind::RightInspector => [0.045, 0.055, 0.075, 0.96],
        DockPanelKind::ContentBrowser => [0.045, 0.055, 0.075, 0.98],
        DockPanelKind::Minimap => [0.015, 0.02, 0.03, 0.98],
        DockPanelKind::StatusStrip => [0.018, 0.024, 0.035, 0.98],
    }
}

fn relative_rect(base: UiRect, min: [f32; 2], max: [f32; 2]) -> Result<UiRect, EngineError> {
    let size = base.size();
    UiRect::new(
        base.min + Vec2::new(size.x * min[0], size.y * min[1]),
        base.min + Vec2::new(size.x * max[0], size.y * max[1]),
    )
}

fn inset(rect: UiRect, px: f32) -> Result<UiRect, EngineError> {
    let amount = px.min(rect.size().x * 0.25).min(rect.size().y * 0.25);
    UiRect::new(
        rect.min + Vec2::splat(amount),
        rect.max - Vec2::splat(amount),
    )
}

fn add_border(
    rects: &mut Vec<OverlayRect>,
    rect: UiRect,
    color: [f32; 4],
    thickness: f32,
) -> Result<(), EngineError> {
    let t = thickness
        .max(1.0)
        .min(rect.size().x * 0.25)
        .min(rect.size().y * 0.25);
    add_rect(
        rects,
        UiRect::new(rect.min, Vec2::new(rect.max.x, rect.min.y + t))?,
        color,
    )?;
    add_rect(
        rects,
        UiRect::new(Vec2::new(rect.min.x, rect.max.y - t), rect.max)?,
        color,
    )?;
    add_rect(
        rects,
        UiRect::new(rect.min, Vec2::new(rect.min.x + t, rect.max.y))?,
        color,
    )?;
    add_rect(
        rects,
        UiRect::new(Vec2::new(rect.max.x - t, rect.min.y), rect.max)?,
        color,
    )
}

fn add_rect(
    rects: &mut Vec<OverlayRect>,
    rect: UiRect,
    color: [f32; 4],
) -> Result<(), EngineError> {
    rects.push(OverlayRect::new(rect.min, rect.max, color)?);
    Ok(())
}
