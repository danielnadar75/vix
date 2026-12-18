pub mod client;
pub mod format;
pub mod manager;
pub mod position;
pub mod presets;
pub mod protocol;
pub mod transport;
pub mod uri;

pub use format::{
    CliFormatJob, MAX_FORMATTER_OUTPUT_BYTES, has_explicit_cli_formatter,
    resolve_cli_formatter_argv, run_cli_formatter_sync, spawn_cli_formatter_async,
};
pub mod ui_state;
pub use ui_state::{
    DiagnosticScope, HoverPopupState, LspPickerItem, LspPickerKind, LspPickerState,
    sanitize_lsp_text,
};
