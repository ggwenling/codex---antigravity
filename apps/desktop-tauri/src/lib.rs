//! Desktop session logic. Tauri commands in the binary call these functions.
//! Timezone, pricing, aggregation, and keyset pagination stay in `ledger-core`.

mod bounds;
mod present;
mod session;

pub use bounds::trusted_shell_url;
pub use session::{
    default_db_path, discover_and_scan, inspect_one, list_page, load_fixtures, locate, refresh,
    save_settings, workbench, InspectorView, LedgerPage, LocateResult, SettingsDraft, Workbench,
};
