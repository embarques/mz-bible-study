//! Internal youth build receipts and rendered PDF checks.
use anyhow::{bail, Context, Result};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn report_dir(artifact: &Path) -> Result<PathBuf> {
    let stem = artifact.file_stem().context("artifact needs a filename")?;
    Ok(crate::paths::generated_dir()?.join("youth-reports").join(stem))
}

pub(crate) fn write(output: &Path, stage: &str, detail: &str) -> Result<()> {
    let dir = report_dir(output)?;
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
    // Keep diagnostic evidence in the internal workspace, outside deliverables.
    let dir = report_dir(pdf)?;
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

/// Check rendered text against each body slide's actual logo boundary.
pub(crate) fn verify_body_floors(bbox: &Path, work: &Path, order: &[u32]) -> Result<()> {
    let html = fs::read_to_string(bbox)?;
    let pages = regex::Regex::new(r"(?s)<page\b[^>]*>(.*?)</page>")?;
    let words = regex::Regex::new(r#"<word\b[^>]*yMax="([0-9.]+)""#)?;
    for (index, page) in pages.captures_iter(&html).enumerate() {
        let path = super::ooxml::slide_path(work, order[index]);
        let xml = fs::read_to_string(&path)?;
        if !xml.contains(r#"name="Marcador de contenido 2""#) { continue; }
        let panel = super::ooxml::fitting::Panel::read(&path, "Marcador de contenido 2")?;
        for word in words.captures_iter(&page[1]) {
            if word[1].parse::<f64>()? > panel.floor_points() + 1.0 {
                bail!("PDF body text reaches the logo boundary on slide {}", index + 1);
            }
        }
    }
    Ok(())
}
