//! SmartArt / diagram text (Propósitos 36pt, Idea / Memorizar).

use std::fs;
use std::path::Path;

use anyhow::{bail, Context, Result};
use regex::Regex;

use super::xml::{self, Elem};

pub fn replace_diagram_texts(
    data_path: &Path,
    drawing_path: Option<&Path>,
    texts: &[String],
    force_drawing_sz: Option<u32>,
) -> Result<()> {
    let xml = fs::read_to_string(data_path).with_context(|| format!("read {}", data_path.display()))?;
    let new_xml = replace_longest_texts(&xml, texts)
        .with_context(|| format!("diagram text count mismatch in {}", data_path.display()))?;
    fs::write(data_path, new_xml).with_context(|| format!("write {}", data_path.display()))?;

    if let Some(dp) = drawing_path {
        if dp.is_file() {
            let dxml = fs::read_to_string(dp).with_context(|| format!("read {}", dp.display()))?;
            let dxml = replace_longest_texts(&dxml, texts).unwrap_or(dxml);
            let dxml = match force_drawing_sz {
                Some(sz) => force_min_sz(&dxml, 5000, sz),
                None => dxml,
            };
            fs::write(dp, dxml).with_context(|| format!("write {}", dp.display()))?;
        }
    }
    Ok(())
}

/// Force every `<a:rPr ... sz="NNNN" ...>` with `sz >= threshold` down to
/// `new_sz` (Propósitos template runs at 5600 → must become 3600, see
/// AGENTS.md hard rule).
pub fn force_propositos_36pt(drawing2: &Path) -> Result<()> {
    let xml = fs::read_to_string(drawing2).with_context(|| format!("read {}", drawing2.display()))?;
    let xml = force_min_sz(&xml, 5000, 3600);
    let xml = fit_propositos_boxes(&xml)?;
    fs::write(drawing2, xml).with_context(|| format!("write {}", drawing2.display()))
}

/// The cached SmartArt text frame is narrower than its blue rectangle. Use the
/// full interior, and grow the final card only when 36pt needs a third line.
fn fit_propositos_boxes(source: &str) -> Result<String> {
    use ab_glyph::{Font, FontRef, ScaleFont};
    let bytes = fs::read("/Applications/Microsoft PowerPoint.app/Contents/Resources/DFonts/calibril.ttf")
        .unwrap_or_else(|_| include_bytes!("../../../assets/fonts/DejaVuSans-Bold.ttf").to_vec());
    let font = FontRef::try_from_slice(&bytes)?;
    let scaled = font.as_scaled(font.pt_to_px_scale(36.0 * 0.75).context("font scale")?);
    let measure = |s: &str| s.chars().map(|c| scaled.h_advance(scaled.glyph_id(c))).sum::<f32>();
    let off = Regex::new(r#"<a:off x="(-?\d+)" y="(-?\d+)""#)?;
    let ext = Regex::new(r#"<a:ext cx="(\d+)" cy="(\d+)""#)?;
    // Plan card sizes and vertical positions first, preserving the staircase.
    let shapes = xml::all_elements(source, "dsp:sp");
    let mut plans: Vec<(usize, i64, i64, i64, i64, i64, i64, i64)> = Vec::new();
    for shape in &shapes {
        let block = &source[shape.start..shape.end];
        let text = xml::all_elements(block, "a:t").iter().map(|t| quick_xml::escape::unescape(t.inner(block, "a:t")).map(|s| s.into_owned())).collect::<std::result::Result<Vec<_>, _>>()?.concat();
        if text.trim().is_empty() { continue; }
        let position = off.captures(block).context("purpose position")?;
        let size = ext.captures(block).context("purpose size")?;
        let x: i64 = position[1].parse()?; let old_y: i64 = position[2].parse()?;
        let cx: i64 = size[1].parse()?; let old_height: i64 = size[2].parse()?;
        let width = (cx - 2 * 213_360) as f32 / 12700.0;
        let mut lines = 1; let mut used = 0.0;
        for word in text.split_whitespace() {
            let w = measure(word);
            if used > 0.0 && used + measure(" ") + w > width { lines += 1; used = w; }
            else { used += if used == 0.0 { w } else { measure(" ") + w }; }
        }
        let height = old_height.max(((scaled.height() * (1.0 + (lines - 1) as f32 * 0.90) + 4.0) * 12700.0) as i64 + 2 * 38_234);
        let y = plans.last().map(|p| old_y.max(p.6 + p.7 + 217_567)).unwrap_or(old_y);
        if y + height > 4_750_000 { bail!("purpose cards cannot fit this text at 36pt within the template"); }
        plans.push((shape.start, x, old_y, cx, old_height, 38_234, y, height));
    }
    let mut out = source.to_owned();
    for shape in shapes.iter().rev() {
        let original = &source[shape.start..shape.end];
        if let Some(&(_, x, _, cx, _, edge, y, height)) = plans.iter().find(|p| p.0 == shape.start) {
            let resized = off.replacen(original, 1, format!(r#"<a:off x="{x}" y="{y}""#)).into_owned();
            let resized = ext.replacen(&resized, 1, format!(r#"<a:ext cx="{cx}" cy="{height}""#)).into_owned();
            let mut resized = Regex::new(r#"[tb]Ins="\d+""#)?.replace_all(&resized, |c: &regex::Captures| format!("{}=\"0\"", &c[0][..4])).into_owned();
            let frame = xml::next_element(&resized, "dsp:txXfrm", 0).context("purpose text frame missing")?;
            let replacement = format!(r#"<dsp:txXfrm><a:off x="{x}" y="{}"/><a:ext cx="{cx}" cy="{}"/></dsp:txXfrm>"#, y + edge, height - 2 * edge);
            resized.replace_range(frame.start..frame.end, &replacement);
            out.replace_range(shape.start..shape.end, &resized);
        } else if original.contains(r#"prst="downArrow""#) {
            let position = off.captures(original).context("purpose arrow position")?;
            let y: i64 = position[2].parse()?;
            if let Some(index) = plans.iter().position(|p| y >= p.2 && y <= p.2 + p.4) {
                let p = &plans[index];
                let arrow_size = ext.captures(original).context("purpose arrow size")?;
                let arrow_height: i64 = arrow_size[2].parse()?;
                let new_y = plans.get(index + 1).map(|next| next.6 - arrow_height - 25_400)
                    .unwrap_or(y + (p.6 + p.7) - (p.2 + p.4));
                // Keep the outgoing connector beyond the text's right inset.
                let new_x = p.1 + p.3 - 127_000;
                let resized = off.replacen(original, 1, format!(r#"<a:off x="{new_x}" y="{new_y}""#)).into_owned();
                out.replace_range(shape.start..shape.end, &resized);
            }
        }
    }
    Ok(out)
}

fn force_min_sz(xml: &str, threshold: u32, new_sz: u32) -> String {
    let re = Regex::new(r#"(<a:rPr\b[^>]*\bsz=")(\d+)("[^>]*>)"#).unwrap();
    re.replace_all(xml, |caps: &regex::Captures| {
        let sz: u32 = caps[2].parse().unwrap_or(0);
        if sz >= threshold {
            format!("{}{}{}", &caps[1], new_sz, &caps[3])
        } else {
            caps[0].to_string()
        }
    })
    .into_owned()
}

fn replace_longest_texts(xml: &str, texts: &[String]) -> Result<String> {
    let nodes = xml::all_elements(xml, "a:t");
    let non_empty: Vec<Elem> = nodes
        .iter()
        .copied()
        .filter(|e| !e.inner(xml, "a:t").trim().is_empty())
        .collect();

    let mut candidates: Vec<Elem> = non_empty
        .iter()
        .copied()
        .filter(|e| e.inner(xml, "a:t").trim().chars().count() > 15)
        .take(texts.len())
        .collect();

    if candidates.len() != texts.len() {
        let n = texts.len();
        candidates = non_empty
            .iter()
            .rev()
            .take(n)
            .rev()
            .copied()
            .collect();
    }
    if candidates.len() != texts.len() {
        bail!(
            "need {} text node(s), found {}",
            texts.len(),
            candidates.len()
        );
    }

    let mut out = String::with_capacity(xml.len());
    let mut cursor = 0usize;
    for (el, text) in candidates.iter().zip(texts.iter()) {
        out.push_str(&xml[cursor..el.start]);
        out.push_str(el.open_tag(xml));
        out.push_str(&xml::escape_text(text));
        out.push_str("</a:t>");
        cursor = el.end;
    }
    out.push_str(&xml[cursor..]);
    Ok(out)
}

/// Overwrite the first `<a:t>` node whose trimmed text is short (`< 40`
/// chars) and contains `:` — the diagram-footer citation slot (e.g. Para
/// Memorizar's `2 Reyes 4:21`).
pub fn set_diagram_citation(data_path: &Path, cite: &str) -> Result<()> {
    let xml = fs::read_to_string(data_path).with_context(|| format!("read {}", data_path.display()))?;
    let nodes = xml::all_elements(&xml, "a:t");
    let target = nodes.into_iter().find(|e| {
        let t = e.inner(&xml, "a:t");
        let s = t.trim();
        !s.is_empty() && s.chars().count() < 40 && s.contains(':')
    });
    let Some(el) = target else { return Ok(()) };
    let new_xml = format!(
        "{}{}{}",
        &xml[..el.start],
        xml::build_t(cite),
        &xml[el.end..]
    );
    fs::write(data_path, new_xml).with_context(|| format!("write {}", data_path.display()))
}

#[cfg(test)]
mod fitting_tests {
    use super::*;
    #[test]
    fn purposes_keep_36pt_and_use_the_full_card_interior() {
        let texts = ["Un propósito breve.", "Otro propósito breve.", "Decidir perdonar de corazón a los que nos han ofendido para experimentar la bendición de Dios."];
        let source = texts.iter().enumerate().map(|(i, text)| format!(r#"<dsp:sp><dsp:spPr><a:xfrm><a:off x="{}" y="{}"/><a:ext cx="8938260" cy="1305401"/></a:xfrm></dsp:spPr><dsp:txBody><a:bodyPr tIns="213360" bIns="213360"/><a:p><a:r><a:rPr sz="3600"/><a:t>{text}</a:t></a:r></a:p></dsp:txBody><dsp:txXfrm><a:off x="0" y="0"/><a:ext cx="7224611" cy="1228933"/></dsp:txXfrm></dsp:sp>"#, i * 788670, i * 1522968)).collect::<String>();
        let fitted = fit_propositos_boxes(&source).unwrap();
        assert_eq!(fitted.matches("sz=\"3600\"").count(), 3);
        assert_eq!(fitted.matches("cx=\"8938260\"").count(), 6);
        assert!(!fitted.contains("cx=\"7224611\""));
        for text in texts { assert!(fitted.contains(text)); }
        assert!(fitted.contains("tIns=\"0\""));
        let last = xml::all_elements(&fitted, "dsp:sp").pop().unwrap();
        let block = &fitted[last.start..last.end];
        let height: i64 = Regex::new(r#"<a:ext cx="8938260" cy="(\d+)""#).unwrap().captures(block).unwrap()[1].parse().unwrap();
        assert!(height > 1_305_401);
        // A longer middle purpose moves the last card down, preserving the gap.
        let middle_long = source.replace(texts[2], "Último propósito breve.").replace(texts[1], texts[2]);
        let fitted = fit_propositos_boxes(&middle_long).unwrap();
        let cards = xml::all_elements(&fitted, "dsp:sp");
        let position = Regex::new(r#"<a:off x="\d+" y="(\d+)""#).unwrap();
        let extent = Regex::new(r#"<a:ext cx="\d+" cy="(\d+)""#).unwrap();
        let second = &fitted[cards[1].start..cards[1].end];
        let third = &fitted[cards[2].start..cards[2].end];
        let second_y: i64 = position.captures(second).unwrap()[1].parse().unwrap();
        let second_height: i64 = extent.captures(second).unwrap()[1].parse().unwrap();
        let third_y: i64 = position.captures(third).unwrap()[1].parse().unwrap();
        assert!(third_y >= second_y + second_height + 217_567);
    }
}
