// linux doesn't use the background service, so this is basically just a stub, for some reason
pub enum BackgroundServiceError {}

pub fn register_service() -> Result<(), BackgroundServiceError> {
    Ok(())
}

pub unsafe fn init_service_security() -> Result<(), BackgroundServiceError> {
    Ok(())
}

pub fn is_service_valid() -> Result<bool, BackgroundServiceError> {
    Ok(true)
}

pub fn is_service_running() -> Result<bool, BackgroundServiceError> {
    Ok(true)
}

pub async fn start_service() -> Result<(), BackgroundServiceError> {
    Ok(())
}

pub async fn stop_service() -> Result<(), BackgroundServiceError> {
    Ok(())
}

pub fn register_service_user() -> Result<(), BackgroundServiceError> {
    Ok(())
}
