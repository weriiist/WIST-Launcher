#[tauri::command]
fn launcher_status() -> String {
    "WIST запущен. Игровой загрузчик пока не подключён.".to_string()
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![launcher_status])
        .run(tauri::generate_context!())
        .expect("error while running WIST");
}