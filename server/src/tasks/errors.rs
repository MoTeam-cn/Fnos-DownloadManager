//! Mapping engine failures into the API error envelope.

use crate::error::AppError;

/// Map an engine error to the API envelope. Unknown GIDs become 404 task_not_found.
pub fn engine_error_to_app(error: crate::engine::EngineError) -> AppError {
    use crate::engine::EngineError;
    match error {
        EngineError::NotRunning => {
            AppError::service_unavailable("engine_unavailable", "下载引擎尚未就绪，请稍后重试。")
        }
        EngineError::Rpc { code, message } => {
            if message.to_ascii_lowercase().contains("not found") {
                AppError::not_found_code("task_not_found", "任务不存在或已被移除。")
            } else {
                AppError::bad_gateway(
                    "engine_error",
                    format!("下载引擎返回错误（{code}）：{message}"),
                )
            }
        }
        EngineError::Transport(_) => {
            AppError::service_unavailable("engine_unavailable", "无法与下载引擎通信，请稍后重试。")
        }
    }
}
