//! WC3-parity runtime dialogs + buttons + custom UI frames (#842).
//!
//! A dialog is presentation, but a button *click* produces a deterministic
//! [`DialogClick`] event (identified by button id) that is fed back into the sim to
//! fire triggers, so the click resolution is validated and reproducible: clicking a
//! button that does not exist errors loudly rather than silently doing nothing. Custom
//! UI frames form a presentation tree ([`UiFrame`]) with recursive visibility control
//! and a one-way projection to the visible text a renderer would draw.

use litd_hash::stable_fingerprint;
use serde::{Deserialize, Serialize};

use crate::EngineError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogButton {
    pub id: String,
    pub text: String,
    /// Optional keyboard shortcut (uppercased ASCII).
    pub hotkey: Option<char>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dialog {
    pub id: String,
    pub title: String,
    pub message: String,
    pub buttons: Vec<DialogButton>,
}

/// The event produced when a player clicks a dialog button. Deterministic input to
/// the sim: identical click -> identical event on every machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DialogClick {
    pub dialog_id: String,
    pub button_id: String,
    pub button_index: usize,
}

impl Dialog {
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        message: impl Into<String>,
    ) -> Result<Self, EngineError> {
        let id = id.into();
        if id.trim().is_empty() {
            return Err(invalid("dialog.id", "must be non-empty"));
        }
        Ok(Self {
            id,
            title: title.into(),
            message: message.into(),
            buttons: Vec::new(),
        })
    }

    /// Add a button. Rejects empty or duplicate button ids.
    pub fn add_button(
        &mut self,
        id: impl Into<String>,
        text: impl Into<String>,
        hotkey: Option<char>,
    ) -> Result<(), EngineError> {
        let id = id.into();
        if id.trim().is_empty() {
            return Err(invalid("dialog.button.id", "must be non-empty"));
        }
        if self.buttons.iter().any(|button| button.id == id) {
            return Err(invalid(
                "dialog.button.id",
                format!("button '{id}' already exists in dialog '{}'", self.id),
            ));
        }
        self.buttons.push(DialogButton {
            id,
            text: text.into(),
            hotkey: hotkey.map(|c| c.to_ascii_uppercase()),
        });
        Ok(())
    }

    /// Resolve a click on `button_id` into a [`DialogClick`]. Errors if the button
    /// is not part of this dialog.
    pub fn click(&self, button_id: &str) -> Result<DialogClick, EngineError> {
        let button_index = self
            .buttons
            .iter()
            .position(|button| button.id == button_id)
            .ok_or_else(|| {
                invalid(
                    "dialog.click",
                    format!("dialog '{}' has no button '{button_id}'", self.id),
                )
            })?;
        Ok(DialogClick {
            dialog_id: self.id.clone(),
            button_id: button_id.to_string(),
            button_index,
        })
    }

    pub fn state_fingerprint(&self) -> Result<String, EngineError> {
        stable_fingerprint(self).map_err(|error| {
            invalid(
                "state_fingerprint",
                format!("failed to fingerprint dialog: {error}"),
            )
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameKind {
    Backdrop,
    Text,
    Button,
    Container,
}

/// A node in a custom UI frame tree. Purely presentation; the renderer walks it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UiFrame {
    pub id: String,
    pub kind: FrameKind,
    pub visible: bool,
    pub text: String,
    pub children: Vec<UiFrame>,
}

impl UiFrame {
    pub fn new(id: impl Into<String>, kind: FrameKind) -> Self {
        Self {
            id: id.into(),
            kind,
            visible: true,
            text: String::new(),
            children: Vec::new(),
        }
    }

    pub fn with_text(mut self, text: impl Into<String>) -> Self {
        self.text = text.into();
        self
    }

    pub fn with_child(mut self, child: UiFrame) -> Self {
        self.children.push(child);
        self
    }

    /// Recursively find a frame by id.
    pub fn find(&self, id: &str) -> Option<&UiFrame> {
        if self.id == id {
            return Some(self);
        }
        self.children.iter().find_map(|child| child.find(id))
    }

    /// Recursively set a frame's visibility. Errors if `id` is not in the tree.
    pub fn set_visible(&mut self, id: &str, visible: bool) -> Result<(), EngineError> {
        if self.set_visible_inner(id, visible) {
            Ok(())
        } else {
            Err(invalid(
                "ui_frame.set_visible",
                format!("frame '{id}' not found in tree rooted at '{}'", self.id),
            ))
        }
    }

    fn set_visible_inner(&mut self, id: &str, visible: bool) -> bool {
        if self.id == id {
            self.visible = visible;
            return true;
        }
        self.children
            .iter_mut()
            .any(|child| child.set_visible_inner(id, visible))
    }

    /// Presentation projection: the text of every visible Text frame, in a
    /// deterministic pre-order walk. A frame hidden by an ancestor is excluded.
    pub fn visible_text(&self) -> Vec<String> {
        let mut out = Vec::new();
        self.collect_visible_text(&mut out);
        out
    }

    fn collect_visible_text(&self, out: &mut Vec<String>) {
        if !self.visible {
            return;
        }
        if self.kind == FrameKind::Text && !self.text.is_empty() {
            out.push(self.text.clone());
        }
        for child in &self.children {
            child.collect_visible_text(out);
        }
    }

    pub fn state_fingerprint(&self) -> Result<String, EngineError> {
        stable_fingerprint(self).map_err(|error| {
            invalid(
                "state_fingerprint",
                format!("failed to fingerprint ui frame: {error}"),
            )
        })
    }
}

fn invalid(field: impl Into<String>, reason: impl Into<String>) -> EngineError {
    EngineError::GamePackageInvalidConfig {
        field: format!("wc3.dialogs.{}", field.into()),
        reason: reason.into(),
    }
}

#[cfg(test)]
#[path = "wc3_dialogs_tests.rs"]
mod wc3_dialogs_tests;
