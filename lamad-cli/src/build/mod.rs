//! PPTX builders — youth (dynamic packing) and adult (fixed 62-slide template).

mod contrast;
mod ooxml;
mod proto;
mod qc;
mod study;
pub mod adult;

pub(crate) use contrast::{apply_adult_chrome_contrast, apply_image_chrome_contrast};
pub(crate) use qc::{assert_unique_image_files, qc_deck};

pub use proto::PROTO;
pub use study::{apply_study, apply_study_value};
pub use ooxml::{resize_definicion_png, resize_section_png};

use std::path::{Path, PathBuf};

use anyhow::Result;

use crate::job::Audience;
use crate::model::adult_study::AdultStudy;

/// Build a study deck for the requested audience.
pub fn build_study(
    study_path: &Path,
    output: &Path,
    template: Option<&Path>,
    audience: Audience,
    export_pdf: bool,
) -> Result<PathBuf> {
    match audience {
        Audience::Youth => study::build_study(study_path, output, template, export_pdf),
        Audience::Adult => adult::study::build_study(study_path, output, template, export_pdf),
    }
}

/// Adult: build from an in-memory study (section folders → model → PPTX).
pub fn build_adult_from_model(
    study: &AdultStudy,
    output: &Path,
    template: Option<&Path>,
    export_pdf: bool,
) -> Result<PathBuf> {
    adult::study::build_from_model(study, output, template, export_pdf)
}

mod youth_report;
