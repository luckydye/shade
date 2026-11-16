//! Text inputs of the S3 library form, shared by the desktop dialog and the
//! touch sheet: created from the store's draft, read back into params.

use gpui::{prelude::*, App, Entity, SharedString, Window};
use gpui_component::input::InputState;
use shade_io::AddS3LibraryParams;

/// Inputs of the open S3 form, in `AddS3LibraryParams` field order.
pub struct S3Inputs {
    pub name: Entity<InputState>,
    pub endpoint: Entity<InputState>,
    pub bucket: Entity<InputState>,
    pub region: Entity<InputState>,
    pub prefix: Entity<InputState>,
    pub access_key_id: Entity<InputState>,
    pub secret_access_key: Entity<InputState>,
}

impl S3Inputs {
    /// Inputs filled with `params` (the store's `s3_draft`).
    pub fn new(params: &AddS3LibraryParams, window: &mut Window, cx: &mut App) -> Self {
        let mut field = |value: &str, placeholder: &str, masked: bool| {
            let value = SharedString::from(value.to_owned());
            let placeholder = SharedString::from(placeholder.to_owned());
            cx.new(|cx| {
                InputState::new(window, cx)
                    .placeholder(placeholder)
                    .masked(masked)
                    .default_value(value)
            })
        };
        Self {
            name: field(params.name.as_deref().unwrap_or(""), "", false),
            endpoint: field(&params.endpoint, "https://s3.example.com", false),
            bucket: field(&params.bucket, "", false),
            region: field(&params.region, "", false),
            prefix: field(params.prefix.as_deref().unwrap_or(""), "optional/path", false),
            access_key_id: field(&params.access_key_id, "", false),
            secret_access_key: field(&params.secret_access_key, "", true),
        }
    }

    /// The entered values, trimmed; empty optional fields are `None`.
    pub fn params(&self, cx: &App) -> AddS3LibraryParams {
        let text = |input: &Entity<InputState>| input.read(cx).value().trim().to_owned();
        let optional = |value: String| (!value.is_empty()).then_some(value);
        AddS3LibraryParams {
            name: optional(text(&self.name)),
            endpoint: text(&self.endpoint),
            bucket: text(&self.bucket),
            region: text(&self.region),
            prefix: optional(text(&self.prefix)),
            access_key_id: text(&self.access_key_id),
            secret_access_key: text(&self.secret_access_key),
        }
    }
}
