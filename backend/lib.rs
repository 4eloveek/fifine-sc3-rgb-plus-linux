pub mod firmware;
pub mod lighting;
pub mod runtime;
pub mod trace;
pub mod usb;
#[cfg(windows)]
mod windows;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Message(String),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error("USB: {0}")]
    Usb(#[from] usb::UsbError),
    #[error("JSON: {0}")]
    Json(#[from] serde_json::Error),
}

#[cfg(target_os = "linux")]
impl From<rusb::Error> for Error {
    fn from(value: rusb::Error) -> Self {
        use usb::UsbError;
        Self::Usb(match value {
            rusb::Error::Access => UsbError::Access,
            rusb::Error::Busy => UsbError::Busy,
            rusb::Error::NoDevice => UsbError::NoDevice,
            rusb::Error::Io => UsbError::Io,
            rusb::Error::Interrupted => UsbError::Interrupted,
            rusb::Error::Timeout => UsbError::Timeout,
            rusb::Error::Pipe => UsbError::Pipe,
            other => UsbError::Other(other.to_string()),
        })
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub fn error(message: impl Into<String>) -> Error {
    Error::Message(message.into())
}
