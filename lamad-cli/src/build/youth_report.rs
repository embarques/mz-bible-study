//! Internal youth build receipts and rendered PDF checks.
use anyhow::{bail, Context, Result};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

fn report_dir(artifact: &Path) -> Result<PathBuf> {
    let stem = artifact.file_stem().context("artifact needs a filename")?;
    Ok(crate::paths::generated_dir()?
        .join("youth-reports")
        .join(stem))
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

/// Audit actual exported scripture pages against the source, independently of
/// the slide writer: section order, single citations, continuation rules and
/// every verse word must agree before the study can be marked complete.
pub(crate) fn verify_scripture(pdf: &Path, study: &crate::model::study::Study) -> Result<()> {
    let output = Command::new("pdftotext").arg(pdf).arg("-").output()?;
    if !output.status.success() {
        bail!("could not verify scripture in PDF");
    }
    audit_scripture_text(&String::from_utf8(output.stdout)?, study)
}

fn audit_scripture_text(text: &str, study: &crate::model::study::Study) -> Result<()> {
    use crate::content::youth_sections::{reading_blocks, scripture_blocks};
    let normalize = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let marker = regex::Regex::new(r"^((?:[1-3]\s+)?[A-Za-zÁÉÍÓÚÜÑáéíóúüñ]+)\s+(\d+):(\d+)\s+")?;
    let book = regex::Regex::new(r"^(?:[1-3]\s+)?[A-Za-zÁÉÍÓÚÜÑáéíóúüñ]+\s+\d+:")?;
    let mut expected = reading_blocks(study)?
        .into_iter()
        .map(|b| ("LECTURA BÍBLICA", b))
        .collect::<Vec<_>>();
    for point in &study.puntos {
        expected.extend(
            scripture_blocks(&point.rango, &point.punto_texto_packs().concat())?
                .into_iter()
                .map(|b| ("Texto Bíblico", b)),
        );
    }
    let mut actual: Vec<(String, String, String)> = Vec::new();
    for page in text.split('\u{000c}') {
        let page = normalize(page);
        let Some((heading, rest)) = ["LECTURA BÍBLICA", "Texto Bíblico"]
            .into_iter()
            .find_map(|h| page.strip_prefix(h).map(|r| (h, r.trim())))
        else {
            continue;
        };
        if book.is_match(rest) {
            let (wanted_heading, block) = expected
                .get(actual.len())
                .context("PDF has an unexpected extra scripture section")?;
            if heading != *wanted_heading {
                bail!("PDF scripture sections are out of order");
            }
            let citation = normalize(&block.cita);
            let content = rest.strip_prefix(&format!("{citation} "))
                .with_context(|| format!("PDF needs an independent {heading} section for {}; combined or repeated citations are forbidden", block.cita))?;
            actual.push((heading.to_owned(), citation, content.to_owned()));
        } else {
            let current = actual
                .last_mut()
                .context("scripture continuation has no passage citation")?;
            if current.0 != heading || !rest.starts_with(|c: char| c.is_ascii_digit()) {
                bail!("invalid scripture continuation");
            }
            current.2.push(' ');
            current.2.push_str(rest);
        }
    }
    if actual.len() != expected.len() {
        bail!("PDF is missing scripture sections");
    }
    for ((_, block), (_, _, content)) in expected.iter().zip(&actual) {
        let mut verses = block.versiculos.clone();
        if let Some(first) = verses.first_mut() {
            *first = marker.replace(first, "$3 ").into_owned();
        }
        if normalize(&verses.join(" ")) != normalize(content) {
            bail!("PDF scripture text differs from source for {}; inspect missing/repeated words, verse markers or citations", block.cita);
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
        if !xml.contains(r#"name="Marcador de contenido 2""#) {
            continue;
        }
        let panel = super::ooxml::fitting::Panel::read(&path, "Marcador de contenido 2")?;
        for word in words.captures_iter(&page[1]) {
            if word[1].parse::<f64>()? > panel.floor_points() + 1.0 {
                bail!(
                    "PDF body text reaches the logo boundary on slide {}",
                    index + 1
                );
            }
        }
    }
    Ok(())
}

/// Audit the generated scripture XML for an unnecessary continuation. This reads
/// the actual slide paragraphs, rather than trusting the packer's page list.
pub(crate) fn verify_scripture_density(work: &Path, order: &[u32]) -> Result<()> {
    use super::ooxml::{fitting::Panel, shape::shape_block, xml};
    let mut previous: Option<(PathBuf, String, Vec<String>)> = None;
    let mut previous_body: Option<(PathBuf, String, String)> = None;
    let book = regex::Regex::new(r"^(?:[1-3]\s+)?[A-Za-zÁÉÍÓÚÜÑáéíóúüñ]+\s+\d+:")?;
    for number in order {
        let path = super::ooxml::slide_path(work, *number);
        let text = fs::read_to_string(&path)?;
        if text.contains(r#"name="Marcador de contenido 2""#) {
            let plain = |name: &str| -> Result<String> {
                let (start, end) = shape_block(&text, name)?;
                let shape = &text[start..end];
                xml::all_elements(shape, "a:t")
                    .iter()
                    .map(|t| {
                        quick_xml::escape::unescape(t.inner(shape, "a:t"))
                            .map(|v| v.into_owned())
                            .map_err(anyhow::Error::from)
                    })
                    .collect::<Result<Vec<_>>>()
                    .map(|v| v.concat())
            };
            let title = plain("Título 1")?;
            let body = plain("Marcador de contenido 2")?;
            if let Some((prior, prior_title, prior_text)) = &previous_body {
                if prior_title == &title {
                    let sentences = crate::pack::split_sentences(&body);
                    if let Some(first) = sentences.first() {
                        let mut unit = first.clone();
                        for following in sentences.iter().skip(1).take_while(|s| s.starts_with('('))
                        {
                            unit.push(' ');
                            unit.push_str(following);
                        }
                        if Panel::read(prior, "Marcador de contenido 2")?
                            .fits(&format!("{prior_text} {unit}"), 3600)
                        {
                            bail!("unnecessary body continuation at slide {number}: its next complete sentence fits on the previous slide");
                        }
                    }
                }
            }
            previous_body = Some((path, title, body));
            previous = None;
            continue;
        }
        previous_body = None;
        let shape = if text.contains(r#"name="TextBox 4""#) {
            "TextBox 4"
        } else if text.contains("LECTURA BÍBLICA") {
            "CuadroTexto 5"
        } else {
            previous = None;
            continue;
        };
        let (start, end) = shape_block(&text, shape)?;
        let part = &text[start..end];
        let paragraphs = xml::all_elements(part, "a:p")
            .iter()
            .map(|p| {
                let paragraph = p.inner(part, "a:p");
                xml::all_elements(paragraph, "a:t")
                    .iter()
                    .map(|t| {
                        quick_xml::escape::unescape(t.inner(paragraph, "a:t"))
                            .map(|v| v.into_owned())
                            .map_err(anyhow::Error::from)
                    })
                    .collect::<Result<Vec<_>>>()
                    .map(|v| v.concat())
            })
            .collect::<Result<Vec<_>>>()?;
        if let Some(first) = paragraphs.first() {
            if !book.is_match(first) {
                if let Some((prior, prior_shape, prior_paragraphs)) = &previous {
                    if prior_shape == shape {
                        let combined = format!("{}\n{first}", prior_paragraphs.join("\n"));
                        let size = if shape == "TextBox 4" { 4000 } else { 4400 };
                        if Panel::read(prior, shape)?.fits(&combined, size) {
                            bail!("unnecessary scripture continuation at slide {number}: its first whole verse fits on the previous slide");
                        }
                    }
                }
            }
        }
        previous = Some((path, shape.to_owned(), paragraphs));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn source() -> crate::model::study::Study {
        serde_json::from_value(serde_json::json!({
            "numero":10,"titulo":"Prueba","lectura":{"cita":"Mateo 13:44","versiculos":["44 Primero."]},
            "propositos":["Uno","Dos","Tres"],"idea_principal":"Idea",
            "para_memorizar":{"texto":"Texto","cita":"Mateo 13:44"},
            "puntos":[{"n":1,"titulo":"Tema","rango":"Mateo 13:44,45; Filipenses 3:7,8",
                "texto_biblico":["Mateo 13:44 Uno.","45 Dos.","Filipenses 3:7 Tres.","8 Cuatro."],
                "A":{"titulo":"A","cuerpo":"Cuerpo."},"B":{"titulo":"B","cuerpo":"Cuerpo."}}],
            "section_images":[]
        })).unwrap()
    }
    #[test]
    fn actual_pdf_text_audit_rejects_combined_citations_repeats_and_lost_words() {
        let correct = "LECTURA BÍBLICA\nMateo 13:44\n44 Primero.\x0cTexto Bíblico\nMateo 13:44,45\n44 Uno. 45 Dos.\x0cTexto Bíblico\nFilipenses 3:7,8\n7 Tres. 8 Cuatro.";
        audit_scripture_text(correct, &source()).unwrap();
        for broken in [
            correct.replace("Mateo 13:44,45\n44", "Mateo 13:44,45; Filipenses 3:7,8\n44"),
            correct.replace("45 Dos.", "45"),
            correct.replace("45 Dos.", "44 Uno. 45 Dos."),
            correct.replace("45 Dos.", "\x0cTexto Bíblico\nMateo 13:44,45\n45 Dos."),
            correct.replace("45 Dos.", "45 D\x0cTexto Bíblico\nos."),
        ] {
            assert!(
                audit_scripture_text(&broken, &source()).is_err(),
                "missed injected error: {broken}"
            );
        }
    }
    #[test]
    fn body_audit_rejects_omissions_and_repeats() {
        let mut study = source();
        study.comentario = Some("Una frase. Otra frase.".into());
        let correct = "COMENTARIO ACERCA DEL PASAJE BÍBLICO Una frase. Otra frase.\x0c1.A- A Cuerpo.\x0c1.B- B Cuerpo.";
        audit_body_text(correct, &study).unwrap();
        assert!(audit_body_text(&correct.replace("Otra frase.", ""), &study).is_err());
        assert!(audit_body_text(
            &correct.replace("Otra frase.", "Otra frase. Otra frase."),
            &study
        )
        .is_err());
    }

    #[test]
    fn density_gate_rejects_unnecessary_continuation_but_keeps_passages_separate() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("ppt/slides");
        fs::create_dir_all(&dir).unwrap();
        let slide = |paragraphs: &[&str]| {
            format!(
                r#"<p:sp><p:nvSpPr><p:cNvPr name="TextBox 4"/></p:nvSpPr><p:spPr><a:xfrm><a:off x="0" y="1000000"/><a:ext cx="11888771" cy="4500000"/></a:xfrm></p:spPr><p:txBody>{}</p:txBody></p:sp>"#,
                paragraphs
                    .iter()
                    .map(|p| format!("<a:p><a:r><a:t>{p}</a:t></a:r></a:p>"))
                    .collect::<String>()
            )
        };
        fs::write(
            dir.join("slide1.xml"),
            slide(&["Mateo 13:44,45", "44 Uno."]),
        )
        .unwrap();
        fs::write(dir.join("slide2.xml"), slide(&["45 Dos."])).unwrap();
        assert!(verify_scripture_density(temp.path(), &[1, 2]).is_err());
        fs::write(
            dir.join("slide2.xml"),
            slide(&["Filipenses 3:7", "7 Otro pasaje."]),
        )
        .unwrap();
        verify_scripture_density(temp.path(), &[1, 2]).unwrap();
        let body_slide = |text: &str| {
            format!("{}<p:sp><p:nvSpPr><p:cNvPr name=\"Título 1\"/></p:nvSpPr><p:txBody><a:p><a:r><a:t>Introducción</a:t></a:r></a:p></p:txBody></p:sp>", slide(&[text]).replace("TextBox 4", "Marcador de contenido 2"))
        };
        fs::write(dir.join("slide1.xml"), body_slide("Primera oración breve.")).unwrap();
        fs::write(dir.join("slide2.xml"), body_slide("Otra oración breve.")).unwrap();
        assert!(verify_scripture_density(temp.path(), &[1, 2]).is_err());
    }
}

/// Compare every rendered body section with its verbatim source as well.
pub(crate) fn verify_bodies(pdf: &Path, study: &crate::model::study::Study) -> Result<()> {
    let output = Command::new("pdftotext").arg(pdf).arg("-").output()?;
    if !output.status.success() {
        bail!("could not audit PDF body text");
    }
    audit_body_text(&String::from_utf8(output.stdout)?, study)
}
fn audit_body_text(text: &str, study: &crate::model::study::Study) -> Result<()> {
    let normalize = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    let body = |raw: &Option<String>, slides: &Option<Vec<String>>| {
        slides
            .as_ref()
            .map(|v| v.join(" "))
            .unwrap_or_else(|| raw.clone().unwrap_or_default())
    };
    let mut expected = vec![
        (
            "COMENTARIO ACERCA DEL PASAJE BÍBLICO".to_owned(),
            body(&study.comentario, &study.comentario_slides),
        ),
        (
            "Introducción".to_owned(),
            body(&study.introduccion, &study.introduccion_slides),
        ),
        (
            "CONCLUSIÓN".to_owned(),
            body(&study.conclusion, &study.conclusion_slides),
        ),
    ];
    for point in &study.puntos {
        for (letter, block) in [("A", &point.a), ("B", &point.b)] {
            expected.push((
                format!("{}.{letter}- {}", point.n, block.titulo),
                body(&block.cuerpo, &block.slides),
            ));
        }
    }
    for (heading, source) in expected {
        if source.trim().is_empty() {
            continue;
        }
        let prefix = format!("{} ", normalize(&heading));
        let actual = text
            .split('\u{000c}')
            .filter_map(|page| normalize(page).strip_prefix(&prefix).map(str::to_owned))
            .collect::<Vec<_>>()
            .join(" ");
        if normalize(&source) != normalize(&actual) {
            bail!("PDF body text differs from verbatim source in {heading}; inspect omissions, repeats or wrong page breaks");
        }
    }
    Ok(())
}
