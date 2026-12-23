mod commands;
mod filesystem;
mod imaging;
mod updates;

pub use filesystem::{
    write_transformed_image, ConflictPolicy, ProcessingProgress, WriteDestination, WriteImageError,
    WriteImageErrorCode, WriteImageRequest, WriteImageResult, WriteOperation,
};
pub use imaging::transform::{
    transform_image, BatchSettings, EncodedTransformation, MetadataDisposition, OutputFormat,
    ProcessingStage, ResizeMode, ResizeSettings, SupportedImageFormat, TransformError,
    TransformationMetadata, ValidationError, ValidationErrorCode,
};

use tauri::{Emitter, Manager};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(updates::Updates::default())
        .menu(updates::menu)
        .on_menu_event(|app, event| {
            if event.id() == updates::CHECK_EVENT {
                let _ = app.emit(updates::CHECK_EVENT, ());
            }
        })
        .setup(|app| {
            app.manage(imaging::ThumbnailCache::new(app.handle())?);
            app.manage(commands::ProcessingCancellation::default());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            updates::check_for_updates,
            updates::install_update,
            commands::discover_images,
            commands::inspect_images,
            commands::generate_thumbnails,
            commands::release_thumbnails,
            commands::clear_thumbnail_cache,
            commands::write_transformed_image,
            commands::cancel_processing,
            commands::clear_processing_cancellation,
            commands::preflight_output_directory,
            commands::open_output_folder
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
