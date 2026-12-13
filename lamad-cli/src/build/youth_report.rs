//! Youth build receipts and rendered PDF checks, kept beside each study's outputs.
use anyhow::{bail, Context, Result};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

pub(crate) fn write(output: &Path, stage: &str, detail: &str) -> Result<()> {
    let parent = output.parent().context("output needs a parent")?;
    let study = if parent.file_name().is_some_and(|name| name == "powerpoint") {
        parent.parent().context("missing study directory")?
    } else {
        parent
    };
    let dir = study.join("reports");
    fs::create_dir_all(&dir)?;
    let report = serde_json::json!({"stage": stage, "detail": detail, "powerpoint": output,
        "pdf": crate::export::default_pdf_path(output)});
    let mut temporary = tempfile::NamedTempFile::new_in(&dir)?;
    use std::io::Write;
    temporary.write_all(serde_json::to_string_pretty(&report)?.as_bytes())?;
    temporary.persist(dir.join("build.json"))?;
    Ok(())
}

pub(crate) fn verify(pdf: &Path, expected_pages: usize) -> Result<PathBuf> {
    let pages = crate::pdf_page_count(pdf)?;
    if pages != expected_pages {
        bail!("PDF has {pages} pages; expected {expected_pages}");
    }
    let text = Command::new("pdftotext")
        .args(["-bbox"])
        .arg(pdf)
        .arg("-")
        .output()
        .context("PDF verification requires Poppler pdftotext")?;
    if !text.status.success() {
        bail!("pdftotext could not inspect {}", pdf.display());
    }
    let bbox = String::from_utf8(text.stdout)?;
    // The renderer must produce text for reading/body slides. Scenic and SmartArt
    // slides can contain text in diagram drawings or pictures.
    if bbox.matches("<word ").count() < expected_pages {
        bail!("PDF contains too little extractable text; inspect the export");
    }
    let page_pattern =
        regex::Regex::new(r#"(?s)<page width="([0-9.]+)" height="([0-9.]+)">(.*?)</page>"#)?;
    let word_pattern = regex::Regex::new(
        r#"<word xMin="(-?[0-9.]+)" yMin="(-?[0-9.]+)" xMax="(-?[0-9.]+)" yMax="(-?[0-9.]+)""#,
    )?;
    for (index, page) in page_pattern.captures_iter(&bbox).enumerate() {
        let width: f64 = page[1].parse()?;
        let height: f64 = page[2].parse()?;
        for word in word_pattern.captures_iter(&page[3]) {
            let xmin: f64 = word[1].parse()?;
            let ymin: f64 = word[2].parse()?;
            let xmax: f64 = word[3].parse()?;
            let ymax: f64 = word[4].parse()?;
            // Some gold headers extend a couple of points above the slide.
            if xmin < -3.0 || ymin < -4.0 || xmax > width + 3.0 || ymax > height + 3.0 {
                bail!("PDF text extends outside slide {}", index + 1);
            }
        }
    }
    let report = pdf.with_extension("bbox.html");
    // Intermediate geometry evidence belongs in reports, not in the PDF tray.
    let parent = pdf.parent().context("PDF needs a parent")?;
    let dir = parent.parent().unwrap_or(parent).join("reports");
    fs::create_dir_all(&dir)?;
    let name = report.file_name().context("missing report filename")?;
    let dest = dir.join(name);
    fs::write(&dest, bbox)?;
    Ok(dest)
}

/// Detect a stale export even when its slide count still matches the rebuild.
pub(crate) fn verify_readings(pdf: &Path, blocks: &[crate::model::study::Lectura]) -> Result<()> {
    let output = Command::new("pdftotext").arg(pdf).arg("-").output()?;
    if !output.status.success() { bail!("could not verify reading citations in PDF"); }
    let text = String::from_utf8(output.stdout)?;
    let pages = text.split('\u{000c}').map(|p| p.split_whitespace().collect::<Vec<_>>().join(" ")).collect::<Vec<_>>();
    for block in blocks {
        let beginning = format!("LECTURA BÍBLICA {} ", block.cita.split_whitespace().collect::<Vec<_>>().join(" "));
        if !pages.iter().any(|page| page.starts_with(&beginning)) {
            bail!("PDF is missing a separate reading section for {}; the export may be stale", block.cita);
        }
    }
    Ok(())
}
