//! Lumina 应用入口：注册 Tauri 命令与共享状态。
//! 默认不联网、不移动原图；索引库在 app_data_dir，纯衍生可重建。

pub mod archive;
pub mod clip;
pub mod commands;
pub mod db;
pub mod dedupe;
pub mod dominant_color;
pub mod exif_reader;
pub mod face;
pub mod face_cluster;
pub mod face_quality;
pub mod face_store;
pub mod filter;
pub mod hash;
pub mod index_report;
pub mod jobs;
pub mod job_errors;
pub mod logging;
pub mod model_registry;
pub mod ocr;
pub mod ocr_store;
pub mod perceptual_hash;
pub mod rating;
pub mod scanner;
pub mod startup;
pub mod tags;
pub mod thumbnail;
pub mod vector_store;
pub mod watcher;
pub mod xmp;

use std::sync::Mutex;
use tauri::{Emitter, Manager};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // setup 永远返回 Ok：初始化失败也把 StartupStatus manage 进去，窗口照常显示，
    // 前端读状态渲染修复页。绝不在这里 panic / 返回 Err。
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        // 在线升级：updater 负责查 latest.json / 下载 / 校验签名 / 跑安装器，
        // process 提供 relaunch（安装完成后自动重启）。两者均为官方插件，无额外配置项。
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .setup(|app| {
            let data_dir = match app.path().app_data_dir() {
                Ok(d) => d,
                Err(e) => {
                    log_error!("[startup] 无法定位应用数据目录: {}", e);
                    app.manage(Mutex::new(startup::StartupStatus {
                        state: "dbOpenFailed".to_string(),
                        message: Some(format!("无法定位应用数据目录: {}", e)),
                        data_dir: String::new(),
                        can_rebuild: false,
                        other_pid: None,
                    }));
                    return Ok(());
                }
            };
            // 日志最早初始化：连 startup 自身的失败也要留下现场（2026-12-03）
            logging::init(&data_dir);
            match startup::try_init(data_dir.clone()) {
                Ok(init) => {
                    app.manage(Mutex::new(init.status));
                    // 启动对账（SPEC §10 承诺的兜底）：把「盘上存在却标着缺失」的记录恢复。
                    // 后台线程 + 短锁，不阻塞首屏；完成后发事件让前端刷新异常数。
                    let reconcile_state = init.app_state.clone();
                    let reconcile_app = app.handle().clone();
                    if let Err(e) = std::thread::Builder::new()
                        .name("lumina-reconcile".to_string())
                        .spawn(move || {
                            let guard = match reconcile_state.conn.lock() {
                                Ok(g) => g,
                                Err(e) => {
                                    log_error!("[reconcile] 拿连接锁失败: {}", e);
                                    return;
                                }
                            };
                            let (cleared, still) = scanner::reconcile_missing_files(&guard);
                            drop(guard);
                            log_info!(
                                "[reconcile] 启动对账完成 cleared={} still_missing={}",
                                cleared,
                                still
                            );
                            if cleared > 0 {
                                let _ = reconcile_app.emit(
                                    "reconcile-complete",
                                    serde_json::json!({ "cleared": cleared, "stillMissing": still }),
                                );
                            }
                        })
                    {
                        log_error!("[reconcile] 启动对账线程失败: {}", e);
                    }
                    app.manage(init.app_state);
                    // 锁句柄必须活到进程退出；drop 即释放，强杀也由 OS 回收。
                    app.manage(init.lock);
                    // P0-6 T4.2：按 settings.watch.enabled（默认 true）自动启动监听。
                    // 失败只打日志，绝不阻塞启动。
                    let state = app.state::<commands::AppState>();
                    commands::autostart_watch(app.handle(), &state);
                }
                Err(e) => {
                    log_error!("[startup] 初始化失败({}): {}", e.state, e.message);
                    app.manage(Mutex::new(e.to_status()));
                }
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::add_scan_root,
            commands::remove_scan_root,
            commands::set_root_enabled,
            commands::scan_directory,
            commands::scan_all,
            commands::list_photos,
            commands::list_photos_page,
            commands::list_years,
            commands::photo_offset_for_year,
            commands::get_stats,
            commands::list_roots,
            commands::add_scan_exclude,
            commands::list_excludes,
            commands::remove_scan_exclude,
            commands::read_thumbnail,
            commands::read_face_thumbnail,
            commands::list_tags,
            commands::create_tag,
            commands::rename_tag,
            commands::delete_tag,
            commands::tag_photos,
            commands::untag_photos,
            commands::tags_for_photo,
            commands::photo_rating,
            commands::set_photo_rating,
            commands::backfill_colors,
            commands::cancel_color_backfill,
            commands::color_report,
            commands::verify_thumbnails,
            commands::regenerate_thumbs,
            commands::index_report,
            commands::storage_usage,
            commands::rebuild_index,
            commands::export_index_report,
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
            commands::log_frontend,
            commands::reveal_in_folder,
            commands::photo_path_by_id,
            // 完全重复 / 几乎相同（2026-12-03）
            commands::duplicate_groups,
            commands::similar_groups,
            commands::backfill_image_hashes,
            // 去重决策与撤销（P1-6）
            commands::dedupe_apply,
            commands::dedupe_undo,
            commands::dedupe_history,
            // 多维筛选（P1-4）
            commands::filter_photos,
            commands::filter_options,
            // 人脸聚类夜间补漏（P1-5）
            commands::run_face_backfill,
            commands::face_backfill_status,
            commands::cancel_face_backfill,
            // XMP sidecar 写回（P1-8，CONTRACT §1）
            commands::xmp_set_enabled,
            commands::xmp_status,
            commands::xmp_write,
            commands::xmp_import,
            // 规则归档（P2-1，CONTRACT §1）
            commands::archive_rule_list,
            commands::archive_rule_save,
            commands::archive_rule_delete,
            commands::archive_preview,
            commands::archive_execute,
            commands::archive_history,
            commands::archive_undo,
            commands::job_stats,
            commands::enqueue_jobs,
            commands::run_jobs,
            commands::cancel_jobs,
            // P0-1 T5.4：暂停 / 继续
            commands::pause_jobs,
            commands::resume_jobs,
            commands::job_runner_states,
            commands::retry_failed_jobs,
            commands::list_job_failures,
            commands::failure_counts,
            commands::retry_job,
            commands::dismiss_failures,
            commands::startup_status,
            commands::open_data_dir,
            commands::rebuild_index_db,
            commands::watch_status,
            commands::watch_start,
            commands::watch_stop,
            commands::watch_rescan,
            commands::watch_set_autostart,
        ])
        .run(tauri::generate_context!());
    if let Err(e) = result {
        log_error!("[startup] 应用运行失败: {}", e);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn modules_compile() {
        // 冒烟：确认所有阶段 1 模块可编译链接
        assert_eq!(2 + 2, 4);
    }
}
