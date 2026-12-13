//! Measure youth text in its own template panel, preserving the template geometry.
use super::shape::{force_run_sz, shape_block, transform_shape};
use ab_glyph::{Font, FontRef, ScaleFont};
use anyhow::{bail, Context, Result};
use regex::Regex;
use std::{fs, path::Path};

pub(crate) struct Panel {
    width: f32,
    height: f32,
    bottom: i64,
    top: i64,
    sans: bool,
    body: bool,
    calibri: bool,
}

impl Panel {
    pub(crate) fn read(path: &Path, name: &str) -> Result<Self> {
        let xml = fs::read_to_string(path)?;
        let (start, end) = shape_block(&xml, name)?;
        let shape = &xml[start..end];
        let off = Regex::new(r#"<a:off\b[^>]*y="(-?\d+)""#)?;
        let ext = Regex::new(r#"<a:ext\b[^>]*cx="(\d+)"[^>]*cy="(\d+)""#)?;
        let y: i64 = off.captures(shape).context("body position missing")?[1].parse()?;
        let y = if name == "TextBox 4" {
            y.max(856_357)
        } else {
            y
        };
        let size = ext.captures(shape).context("body size missing")?;
        let width: i64 = size[1].parse()?;
        let height: i64 = size[2].parse()?;
        let body = name == "Marcador de contenido 2";
        // Youth logos use several picture names (Imagen 8, 19, 2). Locate
        // bottom-band pictures by geometry instead of relying on one name.
        let pictures = Regex::new(r"(?s)<p:pic\b.*?</p:pic>")?;
        let logo_top = pictures
            .find_iter(&xml)
            .filter_map(|picture| {
                off.captures(picture.as_str())
                    .and_then(|c| c[1].parse::<i64>().ok())
            })
            .filter(|top| *top > 3_429_000)
            .min();
        let bottom = if body {
            logo_top
                .map(|top| top - 100_000)
                .unwrap_or((y + height).min(5_897_880))
        } else {
            logo_top
                .map(|top| top - 100_000)
                .unwrap_or(y + height)
                .min(y + height)
                .min(5_897_880)
        };
        Ok(Self {
            width: width as f32 / 12700.0 - 18.0,
            height: (bottom - y) as f32 / 12700.0 - 12.0,
            bottom,
            top: y,
            body,
            calibri: name == "TextBox 4",
            sans: name == "TextBox 4" || name == "CuadroTexto 5" && xml.contains("LECTURA BÍBLICA"),
        })
    }

    pub(crate) fn floor_points(&self) -> f64 {
        self.bottom as f64 / 12700.0
    }

    pub(crate) fn fits(&self, text: &str, size: u32) -> bool {
        static FONT: std::sync::OnceLock<Option<Vec<u8>>> = std::sync::OnceLock::new();
        static BODY: std::sync::OnceLock<Option<Vec<u8>>> = std::sync::OnceLock::new();
        static CALIBRI: std::sync::OnceLock<Option<Vec<u8>>> = std::sync::OnceLock::new();
        static SANS: std::sync::OnceLock<Option<Vec<u8>>> = std::sync::OnceLock::new();
        let bytes = if self.body {
            BODY.get_or_init(|| {
                std::env::var_os("HOME")
                    .and_then(|home| {
                        fs::read(
                            std::path::PathBuf::from(home).join("Library/Fonts/Verlag Light.ttf"),
                        )
                        .ok()
                    })
                    .or_else(|| fs::read("/System/Library/Fonts/Supplemental/Arial.ttf").ok())
            })
        } else if self.calibri {
            CALIBRI.get_or_init(|| {
                fs::read(
                    "/Applications/Microsoft PowerPoint.app/Contents/Resources/DFonts/Calibri.ttf",
                )
                .ok()
                .or_else(|| {
                    std::env::var_os("HOME").and_then(|home| {
                        fs::read(std::path::PathBuf::from(home).join("Library/Fonts/Calibri.ttf"))
                            .ok()
                    })
                })
                .or_else(|| fs::read("/System/Library/Fonts/Supplemental/Arial.ttf").ok())
            })
        } else if self.sans {
            SANS.get_or_init(|| fs::read("/System/Library/Fonts/Supplemental/Arial.ttf").ok())
        } else {
            FONT.get_or_init(|| {
                fs::read("/System/Library/Fonts/Supplemental/Times New Roman.ttf").ok()
            })
        };
        let font = FontRef::try_from_slice(
            bytes
                .as_deref()
                .unwrap_or(include_bytes!("../../../assets/fonts/DejaVuSans-Bold.ttf")),
        )
        .expect("measurement font");
        let points = size as f32 / 100.0;
        let scaled = font.as_scaled(font.pt_to_px_scale(points * 0.75).unwrap());
        let measure = |word: &str| {
            word.chars()
                .map(|c| scaled.h_advance(scaled.glyph_id(c)))
                .sum::<f32>()
        };
        let space = measure(" ");
        let mut lines = 0;
        for paragraph in text.lines() {
            lines += 1;
            let mut used = 0.0;
            for word in paragraph.split_whitespace() {
                let next = measure(word);
                if next > self.width {
                    return false;
                }
                if used > 0.0 && used + space + next > self.width {
                    lines += 1;
                    used = next;
                } else {
                    used += if used == 0.0 { next } else { space + next };
                }
            }
        }
        lines as f32 * points * 1.2 <= self.height
    }

    pub(crate) fn pack(&self, original: &[String]) -> Vec<String> {
        // Repack the complete section: supplied breaks can leave room for the
        // next whole sentence. Body size may adjust from 42pt down to 36pt.
        let packing_size = if self.body { 3600 } else { 4200 };
        let mut packs = Vec::new();
        let mut current = String::new();
        let mut sentences: Vec<String> = Vec::new();
        for sentence in crate::pack::split_sentences(&original.join(" ")) {
            if sentence.starts_with('(') && !sentences.is_empty() {
                sentences.last_mut().unwrap().push(' ');
                sentences.last_mut().unwrap().push_str(&sentence);
            } else {
                sentences.push(sentence);
            }
        }
        for sentence in sentences {
            let trial = if current.is_empty() {
                sentence.clone()
            } else {
                format!("{current} {sentence}")
            };
            if !current.is_empty() && !self.fits(&trial, packing_size) {
                packs.push(std::mem::take(&mut current));
            }
            if current.is_empty() {
                current = sentence;
            } else {
                current.push(' ');
                current.push_str(&sentence);
            }
        }
        if !current.is_empty() {
            packs.push(current);
        }
        // Avoid a tiny final exclamation or closing sentence on its own page.
        if packs.len() > 1 && packs.last().unwrap().chars().count() < 70 {
            let last = packs.len() - 1;
            let combined = format!("{} {}", packs[last - 1], packs[last]);
            if self.body && self.fits(&combined, 3200) {
                packs.pop();
                *packs.last_mut().unwrap() = combined;
            }
        }
        packs
    }

    pub(crate) fn passages(
        &self,
        blocks: &[crate::model::study::Lectura],
        size: u32,
    ) -> Result<Vec<(Vec<String>, Option<String>)>> {
        let marker = Regex::new(r"^((?:[1-3]\s+)?[A-Za-zÁÉÍÓÚÜÑáéíóúüñ]+)\s+(\d+):(\d+)\s+")?;
        let mut pages = Vec::new();
        for block in blocks {
            let mut verses = block.versiculos.clone();
            if let Some(first) = verses.first_mut() {
                *first = marker.replace(first, "$3 ").into_owned();
            }
            let packs = self.verses_at(&verses, &block.cita, size);
            for (index, pack) in packs.into_iter().enumerate() {
                pages.push((pack, (index == 0).then(|| block.cita.clone())));
            }
        }
        Ok(pages)
    }

    fn verses_at(&self, verses: &[String], citation: &str, size: u32) -> Vec<Vec<String>> {
        let mut packs = Vec::new();
        let mut current = Vec::new();
        for verse in verses {
            let mut trial = current.clone();
            trial.push(verse.clone());
            let text = if packs.is_empty() {
                format!("{citation}\n{}", trial.join("\n"))
            } else {
                trial.join("\n")
            };
            if !current.is_empty() && !self.fits(&text, size) {
                packs.push(std::mem::take(&mut current));
            }
            current.push(verse.clone());
        }
        if !current.is_empty() {
            packs.push(current);
        }
        packs
    }

    pub(crate) fn apply(&self, path: &Path, name: &str, text: &str) -> Result<()> {
        let max = if self.sans {
            44
        } else if name == "CuadroTexto 8" {
            (super::body::section_title_font_sz_hundredths(text) / 100).min(30)
        } else {
            42
        };
        let minimum = if name == "CuadroTexto 8" { 20 } else { 24 };
        let size = (minimum..=max)
            .rev()
            .map(|n| n * 100)
            .find(|size| self.fits(text, *size))
            .context("whole sentence cannot fit youth body at 24pt")?;
        let xml = fs::read_to_string(path)?;
        let xml = transform_shape(&xml, name, |shape| {
            let off = Regex::new(r#"<a:off\b[^>]*y="(-?\d+)""#)?;
            let y: i64 = off.captures(shape).context("body position missing")?[1].parse()?;
            if self.bottom <= y {
                bail!("body has no space above logo");
            }
            let ext = Regex::new(r#"(<a:ext\b[^>]*\bcy=")\d+""#)?;
            let position = Regex::new(r#"(<a:off\b[^>]*y=")-?\d+""#)?;
            let positioned = position.replace(shape, format!(r#"${{1}}{}""#, self.top));
            let adjusted = ext
                .replace(&positioned, format!(r#"${{1}}{}""#, self.bottom - self.top))
                .into_owned();
            Ok(force_run_sz(&adjusted, size))
        })?;
        fs::write(path, xml)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn measured_section_fitting_respects_the_long_title_qc_cap() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("slide.xml");
        fs::write(&path, r#"<p:sp><p:nvSpPr><p:cNvPr name="CuadroTexto 8"/></p:nvSpPr><p:spPr><a:xfrm><a:off x="0" y="1000000"/><a:ext cx="4000000" cy="2500000"/></a:xfrm></p:spPr><p:txBody><a:p><a:r><a:rPr sz="2800"/><a:t>Título.</a:t></a:r></a:p></p:txBody></p:sp>"#).unwrap();
        let panel = Panel::read(&path, "CuadroTexto 8").unwrap();
        let title = "3- NUESTRO DEBER, COMO CIUDADANOS DEL REINO";
        panel.apply(&path, "CuadroTexto 8", title).unwrap();
        let xml = fs::read_to_string(&path).unwrap();
        let sizes = Regex::new(r#"sz="(\d+)""#).unwrap();
        assert!(sizes.captures_iter(&xml).all(|c| c[1].parse::<u32>().unwrap() <= 2800));
    }

    #[test]
    fn inherited_verse_frame_is_clamped_before_measurement() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("slide.xml");
        fs::write(&path, r#"<p:sp><p:nvSpPr><p:cNvPr name="TextBox 4"/></p:nvSpPr><p:spPr><a:xfrm><a:off x="0" y="-100000"/><a:ext cx="11888771" cy="8000000"/></a:xfrm></p:spPr><p:txBody><a:p><a:r><a:rPr sz="4400"/><a:t>Verso.</a:t></a:r></a:p></p:txBody></p:sp>"#).unwrap();
        let panel = Panel::read(&path, "TextBox 4").unwrap();
        assert_eq!(panel.top, 856_357);
        assert_eq!(panel.bottom, 5_897_880);
        assert!(panel.height < 400.0);
        panel.apply(&path, "TextBox 4", "Verso.").unwrap();
        let xml = fs::read_to_string(path).unwrap();
        assert!(xml.contains(r#"y="856357""#));
        assert!(xml.contains(r#"cy="5041523""#));
    }

    #[test]
    fn body_uses_actual_logo_name_and_full_available_height() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("slide.xml");
        fs::write(&path, r#"<p:sp><p:nvSpPr><p:cNvPr name="Marcador de contenido 2"/></p:nvSpPr><p:spPr><a:xfrm><a:off x="0" y="1000000"/><a:ext cx="11888771" cy="2000000"/></a:xfrm></p:spPr></p:sp><p:pic><p:nvPicPr><p:cNvPr name="Imagen 19"/></p:nvPicPr><p:spPr><a:xfrm><a:off x="0" y="5734602"/><a:ext cx="815245" cy="582318"/></a:xfrm></p:spPr></p:pic>"#).unwrap();
        let panel = Panel::read(&path, "Marcador de contenido 2").unwrap();
        assert_eq!(panel.bottom, 5_634_602);
        assert!(panel.height > 350.0);
    }

    #[test]
    fn repacking_preserves_words_and_merges_sparse_supplied_pages() {
        let panel = Panel {
            width: 800.0,
            height: 350.0,
            bottom: 6_000_000,
            top: 0,
            sans: false,
            body: true,
            calibri: false,
        };
        let approved = vec![
            "Una frase breve.".to_string(),
            "Otra frase breve.".to_string(),
        ];
        assert_eq!(panel.pack(&approved), vec![approved.join(" ")]);
        let long =
            vec!["Una frase para comprobar la conservación de todas las palabras. ".repeat(30)];
        let packs = panel.pack(&long);
        assert!(packs.len() > 1);
        assert_eq!(
            packs.join(" ").split_whitespace().collect::<Vec<_>>(),
            long[0].split_whitespace().collect::<Vec<_>>()
        );
    }
}
