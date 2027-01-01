use std::path::PathBuf;

/// Errors from loading or parsing simfiles.
#[derive(Debug, thiserror::Error)]
pub enum ChartError {
    /// The file could not be read.
    #[error("cannot read {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    /// The text contains no `#TAG:value;` entries at all.
    #[error("not a simfile: no #TAG:value; entries found")]
    NotSimfile,
    /// The file extension is none of [`crate::SimfileFormat::ALL`].
    #[error("unsupported simfile extension: {0}")]
    UnsupportedExtension(PathBuf),
    /// A song folder holds no step file.
    #[error("no step file (.ssc, .sm, .sma or .dwi) in {0}")]
    NoSimfile(PathBuf),
}
