//! Terminal runtime and application shell for Remeow.

pub mod app;
pub mod domain;
pub mod ui;
pub mod vcs;

use std::{
    future::Future,
    io::{self, IsTerminal},
};

use crossterm::event::EventStream;
use futures_util::pin_mut;

use app::{
    App, RepositoryRequest, Update,
    repository::RepositoryView,
    runtime::{Runtime, RuntimeEvent},
    workers::Workers,
};
use ui::terminal::TerminalSession;

/// Run the interactive shell until the user quits or its terminal closes.
pub async fn run() -> io::Result<()> {
    let workspace = std::env::current_dir()?;
    let stop = stop_signal()?;
    pin_mut!(stop);
    let mut terminal = TerminalSession::enter()?;
    let mut input = EventStream::new();
    let size = terminal.size()?;
    let mut app = App::new(workspace, size.width, size.height);
    let mut runtime = Runtime::new(Workers::<Option<RepositoryView>>::new(Default::default()));
    request_repository(&mut app, &mut runtime, RepositoryRequest::Refresh);

    let result = loop {
        let event = tokio::select! {
            event = runtime.next(&mut input) => event,
            signal = &mut stop => break signal,
        };
        match event {
            Ok(RuntimeEvent::Input(event)) => match app.handle(event) {
                Update::Unchanged => {}
                Update::Redraw => runtime.invalidate(),
                Update::Quit => break Ok(()),
                Update::Repository(request) => request_repository(&mut app, &mut runtime, request),
            },
            Ok(RuntimeEvent::Render) => {
                if let Err(error) = terminal.draw(|frame| ui::draw(frame, &app)) {
                    break if io::stdout().is_terminal() {
                        Err(error)
                    } else {
                        Ok(())
                    };
                }
            }
            Ok(RuntimeEvent::InputClosed) => break Ok(()),
            Ok(RuntimeEvent::Worker(completion)) => {
                app.scanned(completion.result);
                runtime.invalidate();
            }
            Err(_) if !io::stdin().is_terminal() => break Ok(()),
            Err(error) => break Err(error),
        }
    };

    drop(input);
    drop(terminal);
    // The shell does not submit effects yet. Once a client does, it owns
    // reconciliation of these completions before exiting.
    let _ = runtime.workers.shutdown().await;
    result
}

fn request_repository(
    app: &mut App,
    runtime: &mut Runtime<Option<RepositoryView>>,
    request: RepositoryRequest,
) {
    match app.scan(request) {
        Ok((scan, workspace)) => {
            runtime.workers.set_workspace(workspace);
            runtime
                .workers
                .read_blocking(app::workers::ReadKind::Refresh, move |cancel| {
                    scan.load(&cancel)
                });
        }
        Err(error) => app.scanned(Err(error)),
    }
    runtime.invalidate();
}

#[cfg(unix)]
fn stop_signal() -> io::Result<impl Future<Output = io::Result<()>>> {
    use tokio::signal::unix::{SignalKind, signal};

    let mut hangup = signal(SignalKind::hangup())?;
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    Ok(async move {
        tokio::select! {
            _ = hangup.recv() => {}
            _ = terminate.recv() => {}
            _ = interrupt.recv() => {}
        }
        Ok(())
    })
}

#[cfg(not(unix))]
fn stop_signal() -> io::Result<impl Future<Output = io::Result<()>>> {
    Ok(tokio::signal::ctrl_c())
}
