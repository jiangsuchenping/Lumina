//! Lumina 应用入口：注册 Tauri 命令与共享状态。
//! 默认不联网、不移动原图；索引库在 app_data_dir，纯衍生可重建。

pub mod clip;
pub mod commands;
pub mod db;
pub mod exif_reader;
pub mod face;
pub mod face_cluster;
pub mod face_quality;
pub mod face_store;
pub mod hash;
pub mod jobs;
pub mod model_registry;
pub mod ocr;
pub mod ocr_store;
pub mod scanner;
pub mod thumbnail;
pub mod vector_store;

use tauri::Manager;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let data_dir = app.path().app_data_dir().expect("无法定位应用数据目录");
            let state = commands::init_state(data_dir)?;
            app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::add_scan_root,
            commands::remove_scan_root,
            commands::set_root_enabled,
            commands::scan_directory,
            commands::scan_all,
            commands::list_photos,
            commands::get_stats,
            commands::list_roots,
            commands::add_scan_exclude,
            commands::list_excludes,
            commands::remove_scan_exclude,
            commands::read_thumbnail,
            commands::read_face_thumbnail,
            commands::model_status,
            commands::load_model,
            commands::embed_photos,
            commands::search_text,
            commands::ocr_status,
            commands::load_ocr_model,
            commands::ocr_photos,
            commands::search_text_in_image,
            commands::search_by_name,
            commands::get_face_enabled,
            commands::set_face_enabled,
            commands::face_status,
            commands::load_face_model,
            commands::face_photos,
            commands::cluster_faces,
            commands::list_persons,
            commands::set_person_name,
            commands::set_person_locked,
            commands::reassign_face,
            commands::unassign_face,
            commands::set_face_excluded,
            commands::job_stats,
            commands::enqueue_jobs,
            commands::run_jobs,
            commands::cancel_jobs,
            commands::retry_failed_jobs,
        ])
        .run(tauri::generate_context!())
        .expect("Lumina 启动失败");
}

#[cfg(test)]
mod tests {
    #[test]
    fn modules_compile() {
        // 冒烟：确认所有阶段 1 模块可编译链接
        assert_eq!(2 + 2, 4);
    }
}
