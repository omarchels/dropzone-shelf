use serde::Serialize;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("Ошибка ввода-вывода: {0}")]
    Io(#[from] std::io::Error),

    #[error("Ошибка обработки изображения: {0}")]
    Image(#[from] image::ImageError),

    #[error("Ошибка архивации ZIP: {0}")]
    Zip(#[from] zip::result::ZipError),

    #[error("Ошибка обработки PDF: {0}")]
    Pdf(#[from] lopdf::Error),

    #[error("Ошибка HTTP-загрузки: {0}")]
    Http(#[from] reqwest::Error),

    #[error("Ошибка Windows API: {0}")]
    Windows(String),

    #[error("Элемент не найден: {0}")]
    NotFound(String),

    #[error("Некорректные данные: {0}")]
    InvalidInput(String),

    #[error("Внутренняя ошибка: {0}")]
    Internal(String),
}

impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

pub type AppResult<T> = Result<T, AppError>;
