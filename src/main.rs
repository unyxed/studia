use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use gpui::{
    App, Bounds, Context, TitlebarOptions, Window, WindowBounds, WindowOptions, div, prelude::*,
    px, rgb, size,
};
use gpui_platform::application;
use studia::APP_NAME;
use studia::importer::{ImportOptions, import_legacy};

/// Studia command line. With no subcommand the desktop app starts; the
/// importer is explicit-only and is never triggered by GUI launch.
#[derive(Parser)]
#[command(
    name = "studia",
    version,
    about = "A quiet desktop workspace for focused study"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Import a legacy Study v1 installation into a new Studia database.
    ///
    /// The legacy root is read-only: `--from` points at a copy laid out
    /// as config/study/, state/study/, cache/study/, and
    /// share/omarchy/study/ below the given root. Without `--dry-run` a
    /// new database is staged and published atomically; an existing
    /// non-empty destination database is refused.
    Import {
        /// Legacy source root (fixture layout; see docs/MIGRATION.md).
        #[arg(long = "from", value_name = "ROOT")]
        source_root: PathBuf,
        /// Parse, validate, and report counts without writing a database.
        #[arg(long)]
        dry_run: bool,
        /// Write the JSON import report to this path.
        #[arg(long, value_name = "PATH")]
        report: Option<PathBuf>,
        /// Destination database path (default: the Studia XDG database).
        #[arg(long, value_name = "PATH")]
        dest: Option<PathBuf>,
    },
}

fn run_import(
    source_root: PathBuf,
    dry_run: bool,
    report: Option<PathBuf>,
    dest: Option<PathBuf>,
) -> ExitCode {
    let options = ImportOptions {
        source_root,
        dest_db: dest,
        dry_run,
        report_path: report,
    };
    match import_legacy(&options) {
        Ok(report) => {
            print!("{}", report.human_summary());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("error: {}", error.message);
            if let Some(report) = &error.report {
                eprint!("{}", report.human_summary());
            }
            ExitCode::FAILURE
        }
    }
}

struct Workspace;

impl Render for Workspace {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .size_full()
            .justify_center()
            .items_center()
            .gap_3()
            .bg(rgb(0x00fa_fafa))
            .font_family("Liberation Sans")
            .text_color(rgb(0x000a_0a0a))
            .child(div().text_2xl().child(APP_NAME))
            .child(
                div()
                    .text_sm()
                    .text_color(rgb(0x0073_7373))
                    .child("A quiet place to learn."),
            )
    }
}

fn main() -> ExitCode {
    // CLI handling happens before any GPUI initialization. The GUI
    // never imports implicitly: `studia import` is the only entry point.
    if std::env::args_os().len() > 1 {
        let cli = Cli::parse();
        return match cli.command {
            Some(Command::Import {
                source_root,
                dry_run,
                report,
                dest,
            }) => run_import(source_root, dry_run, report, dest),
            None => ExitCode::SUCCESS,
        };
    }

    env_logger::init();
    application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(960.0), px(640.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some(APP_NAME.into()),
                    ..Default::default()
                }),
                app_id: Some("io.github.unyxed.studia".to_owned()),
                ..Default::default()
            },
            |_, cx| cx.new(|_| Workspace),
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
    ExitCode::SUCCESS
}
