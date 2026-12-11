//! Settings commands for the browser extension bridge (see `crate::extension_bridge`).

use std::sync::Arc;

use tauri::State;

use crate::error::AppError;
use crate::extension_bridge::ExtensionBridgeStatus;
use crate::state::AppState;

#[tauri::command]
pub async fn get_extension_bridge_status() -> Result<ExtensionBridgeStatus, AppError> {
    Ok(crate::extension_bridge::status().await)
}

#[tauri::command]
pub async fn set_extension_bridge_settings(
    state: State<'_, Arc<AppState>>,
    enabled: bool,
    port: u16,
) -> Result<ExtensionBridgeStatus, AppError> {
    Ok(crate::extension_bridge::set_settings(state.inner().clone(), enabled, port).await?)
}

#[tauri::command]
pub async fn regenerate_extension_bridge_token() -> Result<ExtensionBridgeStatus, AppError> {
    Ok(crate::extension_bridge::regenerate_token().await?)
}
