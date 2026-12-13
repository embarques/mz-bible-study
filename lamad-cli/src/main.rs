//! lamad — Mount Zion Church Bible-study CLI (Hebrew לָמַד: learn by instruction, practice, or experience).

use anyhow::{bail, Result};
use clap::Parser;
use std::io::IsTerminal;
use std::process::ExitCode;

use lamad::cli::{Cli, Commands};
use lamad::config::Config;
use lamad::job::{Audience, PrepareJob};
use lamad::paths;
use lamad::{build, export, validate};

/// Known long flags that volunteers sometimes glue together
/// (e.g. `--prepare-only--no-review` → `--prepare-only` `--no-review`).
const SPLITTABLE_LONG_FLAGS: &[&str] = &[
    "prepare-only",
    "no-build",
    "no-review",
    "review",
    "no-export-pdf",
    "export-pdf",
    "no-stream",
    "stream",
    "stop-on-error",
    "last",
];

fn normalize_argv(raw: Vec<String>) -> Vec<String> {
    let mut out = Vec::with_capacity(raw.len());
    for arg in raw {
        if let Some(rest) = arg.strip_prefix("--") {
            if !rest.is_empty() && !rest.contains('=') {
                if let Some(parts) = split_glued_long_flags(rest) {
                    out.extend(parts.into_iter().map(|p| format!("--{p}")));
                    continue;
                }
            }
        }
        out.push(arg);
    }
    // Obsolete flags — drop so older scripts/docs keep working.
    out.retain(|a| a != "--no-stream" && a != "--no-review");
    out
}

fn split_glued_long_flags(rest: &str) -> Option<Vec<String>> {
    // Longest-first so `no-review` wins over `review`.
    let mut flags: Vec<&str> = SPLITTABLE_LONG_FLAGS.to_vec();
    flags.sort_by_key(|f| std::cmp::Reverse(f.len()));

    let mut remaining = rest;
    let mut parts = Vec::new();
    while !remaining.is_empty() {
        let mut matched = None;
        for flag in &flags {
            if remaining == *flag {
                matched = Some((*flag, ""));
                break;
            }
            let prefix = format!("{flag}--");
            if let Some(tail) = remaining.strip_prefix(&prefix) {
                matched = Some((*flag, tail));
                break;
            }
        }
        let (flag, tail) = matched?;
        parts.push(flag.to_string());
        remaining = tail;
    }
    if parts.len() >= 2 {
        Some(parts)
    } else {
        None
    }
}

#[cfg(test)]
mod argv_tests {
    use super::*;

    #[test]
    fn splits_glued_prepare_flags() {
        let out = normalize_argv(vec![
            "lamad".into(),
            "prepare".into(),
            "-n".into(),
            "23".into(),
            "--prepare-only--no-review".into(),
        ]);
        assert_eq!(
            out,
            vec![
                "lamad",
                "prepare",
                "-n",
                "23",
                "--prepare-only",
            ]
        );
    }

    #[test]
    fn leaves_normal_flags_alone() {
        let out = normalize_argv(vec![
            "lamad".into(),
            "--prepare-only".into(),
            "--no-review".into(),
        ]);
        assert_eq!(out, vec!["lamad", "--prepare-only"]);
    }
}

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_default_env()
                .add_directive("lamad=info".parse().unwrap()),
        )
        .with_target(false)
        .init();

    match real_main().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e:#}");
            ExitCode::FAILURE
        }
    }
}

async fn real_main() -> Result<()> {
    let cli = Cli::parse_from(normalize_argv(std::env::args().collect()));
    lamad::progress::set_verbosity(cli.verbose);
    let mut cfg = Config::load(cli.config.as_deref())?;
    lamad::paths::init_from_config(&cfg);

    match cli.command {
        None => {
            // Bare `lamad` → TUI if TTY
            if !std::io::stdin().is_terminal() {
                bail!("Need --from and --to (non-interactive). Or run in a TTY for the form.");
            }
            lamad::tui::run_prepare_tui(cfg).await
        }
        Some(Commands::Prepare(args)) => {
            cfg.apply_cli_overrides(
                args.provider.map(Into::into),
                args.api_key.clone(),
                args.model.clone(),
                Some(args.audience.into()),
                Some(args.export_pdf),
            );

            let range = args.range()?;
            match range {
                None => {
                    // Non-TTY with no flags: if exactly one pending PDF, discover all.
                    if !std::io::stdin().is_terminal() {
                        let pending = lamad::scans::list_pending_pdfs()?;
                        if pending.len() == 1 {
                            let job = PrepareJob {
                                pdf: Some(pending[0].clone()),
                                pdf_from: 0,
                                from: 0,
                                to: 0,
                                discover: true,
                                discover_all: true,
                                audience: args.audience.into(),
                                prepare_only: args.prepare_only,
                                force_prepare: args.force_prepare,
                                // --prepare-only = extract from PDF only (implies generate)
                                generate: args.generate || args.prepare_only,
                                gen_images: args.gen_images,
                                gen_definicion: args.gen_definicion,
                                export_pdf: args.export_pdf,
                                review: args.review,
                                template: args.template_effective(),
                                stream: args.stream,
                                stop_on_error: args.stop_on_error,
                            };
                            return lamad::run(job, &cfg).await;
                        }
                        bail!(
                            "prepare without --from/--to requires a TTY, --pdf, or \
                             exactly one PDF in scans/pending/. \
                             Pass --from N --to M, -n N, or --pdf path.pdf"
                        );
                    }
                    lamad::tui::run_prepare_tui(cfg).await
                }
                Some(range) => {
                    let job = PrepareJob {
                        pdf: args.pdf.clone(),
                        pdf_from: range.pdf_from,
                        from: range.from,
                        to: range.to,
                        discover: range.discover,
                        discover_all: range.discover_all,
                        audience: args.audience.into(),
                        prepare_only: args.prepare_only,
                        force_prepare: args.force_prepare,
                        // --prepare-only = extract from PDF only (implies generate)
                        generate: args.generate || args.prepare_only,
                        gen_images: args.gen_images,
                        gen_definicion: args.gen_definicion,
                        export_pdf: args.export_pdf,
                        review: args.review,
                        template: args.template_effective(),
                        stream: args.stream,
                        stop_on_error: args.stop_on_error,
                    };
                    lamad::run(job, &cfg).await
                }
            }
        }
        Some(Commands::Build(args)) => {
            let audience: Audience = args.audience.into();
            let template = args.template.clone().or(args.base.clone());
            if let Some(number) = args.study {
                if audience == Audience::Youth {
                    return tokio::task::spawn_blocking(move || {
                        let folder = lamad::content::youth_sections::folder(number)?;
                        let source = if folder.is_dir() { folder } else {
                            paths::studies_dir(Audience::Youth)?.join(format!("{number}.json"))
                        };
                        let model = lamad::content::youth_sections::load(&source)?;
                        lamad::content::youth_sections::validate(&model)?;
                        let output = match args.output {
                            Some(path) => path,
                            None => paths::study_pptx_path(Audience::Youth, number, &model.titulo)?,
                        };
                        build::build_study(&source, &output, template.as_deref(),
                            Audience::Youth, !args.no_export_pdf)?;
                        Ok(())
                    }).await?;
                }
                return tokio::task::spawn_blocking(move || {
                    let model = lamad::content::validate_local_adult_study(number)?;
                    let output = match args.output {
                        Some(path) => path,
                        None => paths::study_pptx_path(audience, number, &model.titulo)?,
                    };
                    let root = paths::project_root()?;
                    build::adult::bake_adult_definicion_cards_local(number, &model, &root, false)?;
                    lamad::content::verify_adult_section_images(number, &model, &root)?;
                    let pptx = build::build_adult_from_model(&model, &output, template.as_deref(), false)?;
                    if !args.no_export_pdf {
                        let pdf = export::export_one(&pptx)?;
                        println!("PDF: {}", pdf.display());
                    }
                    Ok(())
                }).await?;
            }
            let json = args.json.expect("clap requires JSON or --study");
            let output = match args.output {
                Some(o) => o,
                None => {
                    let data: serde_json::Value =
                        serde_json::from_str(&std::fs::read_to_string(&json)?)?;
                    let n: u32 = data
                        .get("numero")
                        .and_then(|v| v.as_u64().map(|n| n as u32).or_else(|| {
                            v.as_str()
                                .and_then(|s| s.parse().ok())
                        }))
                        .unwrap_or(0);
                    let title = data
                        .get("titulo")
                        .and_then(|v| v.as_str())
                        .unwrap_or("TITLE");
                    paths::study_pptx_path(audience, n, title)?
                }
            };
            let tmpl = template;
            let export_pdf = args.export_pdf;
            tokio::task::spawn_blocking(move || {
                build::build_study(
                    &json,
                    &output,
                    tmpl.as_deref(),
                    audience,
                    export_pdf,
                )
            })
            .await??;
            Ok(())
        }
        Some(Commands::ValidateContent { study, audience, pdf, first_page }) => {
            match Audience::from(audience) {
                Audience::Adult => {
                    if pdf.is_some() { bail!("--pdf on validate-content is currently youth-only"); }
                    lamad::content::validate_local_adult_study(study)?;
                    println!("OK: adult study {study} section files and scenic images");
                }
                Audience::Youth => {
                    let folder = lamad::content::youth_sections::folder(study)?;
                    let path = if folder.is_dir() { folder } else {
                        paths::studies_dir(Audience::Youth)?.join(format!("{study}.json"))
                    };
                    let model = lamad::content::youth_sections::load(&path)?;
                    lamad::content::youth_sections::validate(&model)?;
                    if let (Some(pdf), Some(first)) = (pdf, first_page) {
                        let last = first.checked_add(2).ok_or_else(|| anyhow::anyhow!("page range overflow"))?;
                        lamad::content::scan_coverage::assert_youth_scan_coverage(
                            &model, &pdf, (first, last), cfg.pdftoppm_path.as_deref())?;
                    }
                    println!("OK: youth study {study} content and scenic images");
                }
            }
            Ok(())
        }
        Some(Commands::Validate { pptx }) => {
            validate::validate_pptx(&pptx)?;
            Ok(())
        }
        Some(Commands::ExportPdf(args)) => {
            let pptx = if let Some(p) = args.pptx {
                p
            } else if let Some(n) = args.study {
                export::find_study_pptx(args.audience.into(), n)?
            } else {
                anyhow::bail!(
                    "export-pdf needs a PPTX path or `-n N` (e.g. \
                     lamad export-pdf -n 7 --audience adult)"
                );
            };
            let spin = lamad::progress::Spinner::start(format!(
                "Exporting PDF from {} (PowerPoint)…",
                pptx.file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("deck.pptx")
            ));
            let result = if let Some(out) = args.output {
                export::export_to(&pptx, &out)
            } else {
                export::export_one(&pptx)
            };
            match result {
                Ok(pdf) => {
                    spin.succeed(format!(
                        "{} ({} bytes)",
                        pdf.display(),
                        std::fs::metadata(&pdf).map(|m| m.len()).unwrap_or(0)
                    ));
                    Ok(())
                }
                Err(e) => {
                    spin.fail("PDF export failed");
                    Err(e)
                }
            }
        }
        Some(Commands::Review(args)) => {
            cfg.apply_cli_overrides(
                args.provider.map(Into::into),
                args.api_key.clone(),
                args.model.clone(),
                Some(args.audience.into()),
                None,
            );
            let (from, to) = args.range()?;
            let studies: Vec<u32> = (from..=to).collect();
            let root = paths::project_root()?;
            let pdf = args.pdf.clone();
            let creds = cfg.provider_creds()?;
            let report = lamad::agent::review::run_review_agent(
                lamad::agent::review::ReviewRequest {
                    studies,
                    source_pdf: pdf,
                    expect_pptx: true,
                    audience: args.audience.into(),
                    provider: creds.provider,
                    model: creds.model,
                    api_key: creds.api_key,
                    stream: args.stream,
                    root,
                },
            )
            .await?;
            println!("Review PASS — {}", report.display());
            Ok(())
        }
        Some(Commands::Doctor) => doctor(&cfg),
    }
}

fn doctor(cfg: &Config) -> Result<()> {
    println!("lamad doctor");
    println!("  version: {}", env!("CARGO_PKG_VERSION"));

    let root = paths::project_root()?;
    println!("  project_root: {}", root.display());

    match paths::master_template(Audience::Youth) {
        Ok(p) => println!("  template (youth): OK — {}", p.display()),
        Err(e) => println!("  template (youth): FAIL — {e}"),
    }

    println!(
        "  agent_provider: {} ({})",
        cfg.agent_provider.as_str(),
        cfg.agent_provider.display_name()
    );

    match &cfg.cursor_api_key {
        Some(k) if !k.is_empty() => {
            let masked = mask_key(k);
            println!("  cursor_api_key: OK — {masked}");
        }
        _ => println!(
            "  cursor_api_key: MISSING — set in config.toml or CURSOR_API_KEY"
        ),
    }
    match &cfg.openai_api_key {
        Some(k) if !k.is_empty() => {
            let masked = mask_key(k);
            println!("  openai_api_key: OK — {masked}");
        }
        _ => println!(
            "  openai_api_key: MISSING — set in config.toml or OPENAI_API_KEY (needed for chatgpt)"
        ),
    }
    match cfg.agent_provider {
        lamad::agent::AgentProvider::Cursor => {
            println!("  youth model: {}", cfg.cursor_model);
            println!(
                "  adult model: {}",
                if cfg.adult_cursor_model.trim().is_empty() {
                    cfg.cursor_model.as_str()
                } else {
                    cfg.adult_cursor_model.as_str()
                }
            );
        }
        lamad::agent::AgentProvider::ChatGpt => {
            println!(
                "  active models: chat={} image={}",
                cfg.openai_model, cfg.openai_image_model
            );
        }
    }
    if let Err(e) = cfg.provider_creds() {
        println!("  active credentials: FAIL — {e:#}");
    } else {
        println!("  active credentials: OK");
    }

    let scans = paths::scans_dir()?;
    let writable = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(scans.join(".doctor-write-test"))
        .map(|_| {
            let _ = std::fs::remove_file(scans.join(".doctor-write-test"));
            true
        })
        .unwrap_or(false);
    println!(
        "  scans/: {} — {}",
        if writable { "OK writable" } else { "FAIL" },
        scans.display()
    );

    if cfg!(target_os = "macos") {
        if export::powerpoint_available() {
            println!("  PowerPoint (macOS): OK");
        } else {
            println!("  PowerPoint (macOS): not detected (PDF export will fail)");
        }
    } else {
        println!("  PowerPoint PDF export: n/a (macOS only) — use --no-export-pdf");
    }

    println!("  {}", lamad::pdftoppm::doctor_line(cfg.pdftoppm_path.as_deref()));
    if let Some(p) = &cfg.pdftoppm_path {
        println!("  pdftoppm_path (config): {}", p.display());
    }
    println!("  {}", lamad::discover::doctor_line());

    Ok(())
}

fn mask_key(k: &str) -> String {
    if k.len() > 8 {
        format!("{}…", &k[..4])
    } else {
        "(set)".into()
    }
}
