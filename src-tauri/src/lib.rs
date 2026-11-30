#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![])
        .run(tauri::generate_context!())
        .expect("Lumina 启动失败");
}

#[cfg(test)]
mod tests {
    #[test]
    fn app_entry_compiles() {
        // 阶段 0 冒烟测试：确认 lib.rs 可编译
        assert_eq!(2 + 2, 4);
    }
}
