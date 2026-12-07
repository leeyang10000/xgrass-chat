// The desktop shell is a GUI app in both debug and release builds: never open
// the Windows console window.
#![windows_subsystem = "windows"]

use std::sync::Arc;

use serde_json::Value;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{Emitter, Manager, State};
use xgrass_core::{AttachmentInput, ChatService, Config, ProviderInput, Settings};

struct AppState {
    service: Arc<ChatService>,
}

#[tauri::command]
async fn chat_send(
    state: State<'_, AppState>,
    text: String,
    attachments: Option<Vec<AttachmentInput>>,
) -> Result<(), String> {
    state
        .service
        .send_user_message(text, attachments.unwrap_or_default())
}

#[tauri::command]
fn chat_abort(state: State<'_, AppState>) {
    state.service.abort();
}

#[tauri::command]
fn chat_history(state: State<'_, AppState>) -> Value {
    state.service.history()
}

#[tauri::command]
fn chat_meta(state: State<'_, AppState>) -> Value {
    state.service.meta()
}

#[tauri::command]
fn chat_schedules(state: State<'_, AppState>) -> Value {
    serde_json::json!({ "schedules": state.service.schedules() })
}

#[tauri::command]
fn chat_settings(state: State<'_, AppState>) -> Value {
    state.service.settings()
}

#[tauri::command]
async fn chat_apply_settings(
    state: State<'_, AppState>,
    settings: Settings,
) -> Result<Value, String> {
    state.service.apply_settings(settings).await
}

#[tauri::command]
fn chat_providers(state: State<'_, AppState>) -> Value {
    state.service.providers()
}

#[tauri::command]
fn chat_env_status(state: State<'_, AppState>, names: Vec<String>) -> Value {
    state.service.env_status(names)
}

#[tauri::command]
async fn chat_list_remote_models(
    state: State<'_, AppState>,
    base_url: Option<String>,
    api_key: Option<String>,
    provider_id: Option<String>,
) -> Result<Value, String> {
    state
        .service
        .list_remote_models(
            base_url.as_deref().unwrap_or_default(),
            api_key,
            provider_id,
        )
        .await
}

#[tauri::command]
async fn chat_save_provider(
    state: State<'_, AppState>,
    provider: ProviderInput,
) -> Result<Value, String> {
    state.service.save_provider(provider).await
}

#[tauri::command]
async fn chat_delete_provider(state: State<'_, AppState>, id: String) -> Result<Value, String> {
    state.service.delete_provider(&id).await
}

#[tauri::command]
async fn chat_select_model(
    state: State<'_, AppState>,
    provider: String,
    model: String,
) -> Result<Value, String> {
    state.service.select_model(&provider, &model).await
}

#[tauri::command]
fn chat_appearance(
    state: State<'_, AppState>,
    theme: Option<String>,
    palette: Option<String>,
) -> Result<Value, String> {
    state.service.save_appearance(theme, palette)
}

fn show_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn toggle_main_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        if window.is_visible().unwrap_or(false) {
            let _ = window.hide();
        } else {
            show_main_window(app);
        }
    }
}

fn setup_tray(app: &mut tauri::App) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "显示 Xgrass", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "退出", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &quit])?;
    let icon = tauri::image::Image::from_bytes(include_bytes!("../icons/icon.png"))?;

    let tray = TrayIconBuilder::with_id("main")
        .icon(icon)
        .tooltip("Xgrass Chat")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "show" => show_main_window(app),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                toggle_main_window(tray.app_handle());
            }
        })
        .build(app)?;

    // Keep the tray icon alive for the whole application lifetime. Tauri also
    // registers it in the resource table, but keeping the handle makes that
    // contract explicit.
    app.manage(tray);
    Ok(())
}

fn main() {
    tauri::Builder::default()
        // Must be registered first: the second launch hands its arguments to
        // this callback and then exits, so the existing process can surface
        // the window it hid in the tray.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main_window(app);
        }))
        .setup(|app| {
            let config = Config::from_env()?;
            // `setup` runs on the main thread, outside Tokio. Build and start
            // the service inside Tauri's runtime so its event pump and
            // scheduler can spawn.
            let service = tauri::async_runtime::block_on(async move {
                let service = ChatService::new(config).await?;
                service.start();
                Ok::<_, String>(service)
            })?;

            let handle = app.handle().clone();
            let mut receiver = service.subscribe();
            tauri::async_runtime::spawn(async move {
                while let Ok(event) = receiver.recv().await {
                    let _ = handle.emit("chat-event", event);
                }
            });

            app.manage(AppState {
                service: Arc::new(service),
            });
            setup_tray(app)?;
            Ok(())
        })
        .on_window_event(|window, event| {
            // The window keeps running in the tray. Use the tray menu to quit,
            // or left-click the tray icon to show/hide it again.
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main" {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            chat_send,
            chat_abort,
            chat_history,
            chat_meta,
            chat_schedules,
            chat_settings,
            chat_apply_settings,
            chat_providers,
            chat_env_status,
            chat_list_remote_models,
            chat_save_provider,
            chat_delete_provider,
            chat_select_model,
            chat_appearance
        ])
        .run(tauri::generate_context!())
        .expect("error while running Xgrass Chat");
}
