// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

//! Terminal runtime and application shell for Remeow.

pub mod adapter;
pub mod agent;
pub mod app;
mod checks;
pub mod config;
pub mod daemon;
pub mod domain;
pub mod handoff;
mod lsp;
mod markdown;
pub mod packet;
mod review;
pub use review::summary as review_summary;
pub mod store;
mod syntax;
pub(crate) mod tracker;
pub mod ui;
pub mod vcs;

use std::{
    collections::BTreeMap,
    future::Future,
    io::{self, IsTerminal},
    path::PathBuf,
    time::Duration,
};

use crossterm::event::EventStream;
use futures_util::pin_mut;
use tokio_util::sync::CancellationToken;

use app::{
    App, RepositoryRequest, Update, binding, conversations, directives,
    explore::{Request as ExploreRequest, Response as ExploreResponse},
    language,
    repository::RepositoryView,
    runtime::{Runtime, RuntimeEvent},
    search,
    workers::{Lane, ReadKind, Workers},
};
use config::{Loaded, Options, Sources};
use ui::terminal::{LateAnswer, TerminalSession, input_disconnected};

/// Run the interactive shell until the user quits or its terminal closes.
pub async fn run() -> io::Result<()> {
    run_with_config(Options::default()).await
}

enum ReadResult {
    Repository(Option<Box<RepositoryView>>),
    Config(Box<Loaded>),
    Explore(Box<ExploreResponse>),
    Picker,
    PickerPreview(Box<search::Preview>),
    SymbolQuery(u64),
    LanguagePlan(Box<lsp::Plan>, Option<bool>),
    LanguageResume(Vec<lsp::Plan>),
    LanguageStopped(io::Result<()>),
    LanguageChoice(io::Result<(Box<lsp::Plan>, Option<bool>)>),
    Directive(Box<DirectiveCompletion>),
    Binding(Box<io::Result<binding::Response>>),
    AgentLaunch(Box<app::launch::Response>),
    WorkspaceSession(Box<app::workspace_sessions::ResultView>),
    Dashboard(Box<app::dashboard::ResultView>),
    LiveStatus(Box<app::live_status::ResultView>),
    WorktreeFiles(app::file_list::Reading),
    /// The binding that was asked, and whether it listens.
    AgentCheck(i64, Option<Result<(), String>>),
    /// The files keep their colors themselves.
    Colors,
    Checks(Vec<checks::CheckRun>),
    OpenLink(io::Result<()>),
    References(Vec<packet::Reference>),
    Artifact(Box<adapter::artifact::View>),
    ArtifactOpened(PathBuf, i64, io::Result<Option<tempfile::TempPath>>),
    WorktreeTask(
        Box<(
            io::Result<app::worktree_tasks::Response>,
            app::worktree_tasks::Form,
        )>,
    ),
    Tracker(Box<app::tracker::Response>),
    Editor(adapter::editor::Opened),
    Handoff(Box<HandoffCompletion>),
    Checkpoint(i64),
    Round(app::rounds::Finished),
    Reject(Box<app::reject::Response>),
    ConversationRead(Box<conversations::Reading>),
    ConversationWrite(conversations::Response),
}

struct HandoffCompletion {
    outcome: io::Result<app::handoff::Response>,
    draft: Option<Box<app::handoff::DraftForm>>,
}

struct DirectiveCompletion {
    outcome: io::Result<directives::Response>,
    draft: Option<Box<directives::Draft>>,
}

/// Run the shell with explicit configuration discovery and CLI overrides.
pub async fn run_with_config(options: Options) -> io::Result<()> {
    let workspace = std::env::current_dir()?;
    let backend_choice = options.backend.clone();
    daemon::enable();
    let early_monitor = (options.directory.is_none() && backend_choice == vcs::BackendChoice::Auto)
        .then(|| app::watch::Early::start(workspace.clone()));
    let (mut sources, mut config_root, mut directory_mode, loaded, navigation) =
        tokio::task::spawn_blocking({
            let workspace = workspace.clone();
            let backend_choice = backend_choice.clone();
            move || {
                let directory_mode = options.directory.is_some();
                let view_name = options.view.clone();
                let explicit_workspace = options.explicit_workspace;
                if view_name.as_ref().is_some_and(|name| {
                    name.is_empty()
                        || name.len() > 64
                        || !name
                            .bytes()
                            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_'))
                }) {
                    return Err(io::Error::other(
                        "View name must contain 1–64 letters, digits, hyphens or underscores",
                    ));
                }
                let root = if let Some(directory) = &options.directory {
                    directory.canonicalize()?
                } else {
                    config::workspace_root(&workspace).unwrap_or(workspace)
                };
                let sources = Sources::new(options, &root).map_err(config_error)?;
                let cancel = CancellationToken::new();
                ask_trust(&sources, &root, directory_mode, &cancel)?;
                let loaded = sources
                    .load_pair_for(&root, directory_mode, &cancel)
                    .map_err(config_error)?;
                let (navigation, target) = if directory_mode {
                    (app::worktree_navigation::History::default(), root.clone())
                } else {
                    app::worktree_navigation::History::open(
                        &root,
                        backend_choice,
                        &loaded.effective,
                        view_name,
                        !explicit_workspace,
                    )
                };
                let loaded = if target == root {
                    loaded
                } else {
                    ask_trust(&sources, &target, directory_mode, &cancel)?;
                    sources
                        .load_pair_for(&target, directory_mode, &cancel)
                        .map_err(config_error)?
                };
                Ok::<_, io::Error>((sources, target, directory_mode, loaded, navigation))
            }
        })
        .await
        .map_err(io::Error::other)??;
    let stop = stop_signal()?;
    pin_mut!(stop);
    let mut terminal = TerminalSession::enter()?;
    let mut late_answer = LateAnswer::default();
    let mut loaded = loaded;
    let truecolor = std::env::var("COLORTERM")
        .is_ok_and(|value| matches!(value.as_str(), "truecolor" | "24bit"));
    if sources.needs_background(&loaded.effective, truecolor) {
        ask_background(&mut terminal, &mut sources, &mut late_answer);
        let (sources, root) = (sources.clone(), config_root.clone());
        loaded = tokio::task::spawn_blocking(move || {
            sources
                .load_pair_for(&root, directory_mode, &CancellationToken::new())
                .map_err(config_error)
        })
        .await
        .map_err(io::Error::other)??;
    }
    let mut input = EventStream::new();
    let size = terminal.size()?;
    let mut app = App::new(&config_root, size.width, size.height);
    app.navigation = navigation;
    app.backend_choice = backend_choice;
    app.sessions.seed(&app.navigation);
    let indexed = std::env::var("TERM").is_ok_and(|value| value.contains("256color"));
    let no_color = std::env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty());
    let dumb = std::env::var_os("TERM").is_some_and(|value| value == "dumb");
    let mut user_settings = loaded.user;
    terminal.mouse_capture(loaded.effective.mouse.capture)?;
    app.configure_terminal(loaded.effective, truecolor, indexed, no_color, dumb);
    if loaded.undecided {
        app.config_notice = Some(config::UNTRUSTED_NOTICE.into());
    }
    app.ask_keys();
    let mut runtime = Runtime::new(Workers::<ReadResult>::new(Default::default()));
    let initial = if directory_mode {
        RepositoryRequest::OpenFolder(config_root.clone())
    } else {
        RepositoryRequest::Refresh
    };
    let (found_sender, mut found_receiver) = tokio::sync::mpsc::unbounded_channel();
    app.found_sender = Some(found_sender);
    app.early_monitor = early_monitor;
    request_repository(&mut app, &mut runtime, initial);

    let mut chat_tick = tokio::time::interval(Duration::from_millis(750));
    chat_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut reconcile_after_scan = None;
    let (picker_sender, mut picker_receiver) = tokio::sync::mpsc::unbounded_channel();
    let (language_sender, mut language_receiver) = tokio::sync::mpsc::channel(24);
    let mut language_clients = LanguageClients::default();
    let result = loop {
        if let Some(request) = app.handoff_contents() {
            request_handoff(&mut app, &mut runtime, request);
        }
        if let Some((workspace, agent)) = app.agent_check() {
            let settings = app.settings.clone();
            runtime
                .workers
                .read(ReadKind::AgentCheck, move |cancel| async move {
                    let answer = adapter::check_agent(workspace, &agent, settings, cancel).await;
                    Ok(ReadResult::AgentCheck(agent.id, answer))
                });
        }
        let uncolored = app.uncolored();
        if !uncolored.is_empty() {
            runtime
                .workers
                .read_blocking(ReadKind::Colors, move |cancel| {
                    for file in uncolored {
                        for side in [review::Side::Current, review::Side::Base] {
                            file.read_syntax(side, &cancel);
                        }
                    }
                    Ok(ReadResult::Colors)
                });
        }
        let event = tokio::select! {
            biased;
            signal = &mut stop => break signal,
            () = wait_input_deadline(app.input_deadline()) => Ok(RuntimeEvent::InputDeadline),
            () = app.wait_worktree_change() => Ok(RuntimeEvent::WorktreeChanged),
            _ = chat_tick.tick() => {
                // A disconnected Unix PTY may close without delivering SIGHUP.
                if input_disconnected() {
                    break Ok(());
                }
                Ok(RuntimeEvent::PollConversation)
            },
            Some(batch) = picker_receiver.recv() => {
                let update = app.picker_batch(batch);
                apply_search_result(&mut app, &mut runtime, update);
                continue;
            },
            Some(found) = found_receiver.recv() => {
                if app.found(found) {
                    runtime.invalidate();
                }
                continue;
            },
            Some(event) = language_receiver.recv() => {
                match app.language_event(event) {
                    Update::Language(work) => language_clients.request(
                        &mut app, &mut runtime, work, &language_sender,
                    ),
                    Update::Search(search::Work::Query) => request_picker_query(&mut app, &mut runtime, &picker_sender),
                    update => apply_search_result(&mut app, &mut runtime, update),
                }
                continue;
            },
            event = runtime.next(&mut input) => event,
        };
        match event {
            Ok(RuntimeEvent::Input(event)) if late_answer.takes(&event) => {}
            Ok(event @ (RuntimeEvent::Input(_) | RuntimeEvent::InputDeadline)) => match match event
            {
                RuntimeEvent::Input(event) => app.handle(event),
                RuntimeEvent::InputDeadline => app.input_tick(tokio::time::Instant::now()),
                _ => unreachable!(),
            } {
                Update::Unchanged => {}
                Update::Redraw => runtime.invalidate(),
                Update::Quit => break Ok(()),
                Update::MouseCapture(enabled) => {
                    terminal.mouse_capture(enabled)?;
                    let name = if enabled { "Mouse on" } else { "Mouse off" };
                    if app.settings.is_configured("mouse.capture") {
                        app.choice_for_this_run(name);
                    } else {
                        app.choice_remembered(name, sources.remembered.keep_mouse(enabled));
                    }
                    runtime.invalidate();
                }
                Update::ScreenReader(on) => {
                    let name = if on {
                        "Screen reader mode on"
                    } else {
                        "Screen reader mode off"
                    };
                    if app.settings.is_configured("screen_reader") {
                        app.choice_for_this_run(name);
                    } else {
                        app.choice_remembered(name, sources.remembered.keep_screen_reader(on));
                    }
                    runtime.invalidate();
                }
                Update::RememberScheme(id) => {
                    app.choice_remembered(
                        &format!("Color scheme {id}"),
                        sources.remembered.keep_scheme(&id),
                    );
                    // The configured color overrides apply on top of the scheme.
                    request_config(
                        &mut app,
                        &mut runtime,
                        &sources,
                        &config_root,
                        directory_mode,
                    );
                }
                Update::RememberKeys(keys) => {
                    app.keys_remembered(keys, sources.remembered.keep_keys(keys));
                    request_config(
                        &mut app,
                        &mut runtime,
                        &sources,
                        &config_root,
                        directory_mode,
                    );
                    runtime.invalidate();
                }
                Update::Repository(request) => request_repository(&mut app, &mut runtime, request),
                Update::Explore(request) => request_explore(&mut app, &mut runtime, request),
                Update::Search(search::Work::Query) => {
                    request_picker_query(&mut app, &mut runtime, &picker_sender)
                }
                Update::Search(search::Work::Preview) => {
                    request_picker_preview(&mut app, &mut runtime)
                }
                Update::Language(work) => {
                    language_clients.request(&mut app, &mut runtime, work, &language_sender);
                }
                Update::Directive(request) => request_directive(&mut app, &mut runtime, request),
                Update::Agent(request) => {
                    match runtime.workers.effect(move |_| async move {
                        let outcome = tokio::task::spawn_blocking(move || request.run())
                            .await
                            .map_err(io::Error::other)
                            .and_then(|result| result.map_err(io::Error::other));
                        Ok(ReadResult::Binding(Box::new(outcome)))
                    }) {
                        Ok(ticket) => app.binding_ticket = Some(ticket),
                        Err(error) => {
                            app.finish_binding(Err(error));
                        }
                    }
                    runtime.invalidate();
                }
                Update::DashboardRefresh => request_dashboard(&mut app, &mut runtime),
                Update::WorkspaceSession(request) => {
                    let result = runtime.workers.effect(move |_| async move {
                        tokio::task::spawn_blocking(move || request.run())
                            .await
                            .map_err(io::Error::other)?
                            .map(|result| ReadResult::WorkspaceSession(Box::new(result)))
                            .map_err(config_error)
                    });
                    match result {
                        Ok(ticket) => {
                            app.sessions.ticket = Some(ticket);
                            app.sessions.notice = Some("Reading saved layouts…".into());
                        }
                        Err(error) => app.sessions.notice = Some(error.to_string()),
                    }
                    runtime.invalidate();
                }
                Update::WorktreeTask(request) => {
                    let form = request.form();
                    let retry = form.clone();
                    match runtime.workers.effect(move |cancel| async move {
                        let outcome = tokio::task::spawn_blocking(move || request.run(&cancel))
                            .await
                            .map_err(io::Error::other)
                            .and_then(|result| result.map_err(config_error));
                        Ok(ReadResult::WorktreeTask(Box::new((outcome, form))))
                    }) {
                        Ok(ticket) => app.worktree_task_ticket = Some(ticket),
                        Err(error) => {
                            app.modal = Some(app::Modal::WorktreeTask(
                                app::worktree_tasks::Dialog::Draft(retry),
                            ));
                            app.worktree_task_notice = Some(error.to_string());
                        }
                    }
                    runtime.invalidate();
                }
                Update::Tracker(request) => {
                    let settings = app.settings.clone();
                    let ordered = request.effect();
                    let job = move |cancel| async move {
                        request
                            .run(settings, cancel)
                            .await
                            .map(|response| ReadResult::Tracker(Box::new(response)))
                            .map_err(config_error)
                    };
                    let ticket = if ordered {
                        runtime.workers.effect(job)
                    } else {
                        Ok(runtime.workers.read(ReadKind::Tracker, job))
                    };
                    match ticket {
                        Ok(ticket) => app.tracker.ticket = Some(ticket),
                        Err(error) => app.finish_tracker(None, Err(error)),
                    }
                    runtime.invalidate();
                }
                Update::Launch(request) => {
                    let sources = sources.clone();
                    match runtime.workers.effect(move |cancel| async move {
                        request
                            .run(sources, cancel)
                            .await
                            .map(|response| ReadResult::AgentLaunch(Box::new(response)))
                            .map_err(config_error)
                    }) {
                        Ok(ticket) => app.launch_ticket = Some(ticket),
                        Err(error) => app.launch_error(error),
                    }
                    runtime.invalidate();
                }
                Update::Handoff(request) => {
                    request_handoff(&mut app, &mut runtime, *request);
                }
                Update::ConversationRefresh => {
                    request_conversation(&mut app, &mut runtime);
                    runtime.invalidate();
                }
                Update::Conversation(request) => {
                    let settings = app.settings.clone();
                    match runtime.workers.effect(move |cancel| async move {
                        request
                            .run(settings, cancel)
                            .await
                            .map_err(io::Error::other)
                            .map(ReadResult::ConversationWrite)
                    }) {
                        Ok(ticket) => app.chat.effect = Some(ticket),
                        Err(error) => app.chat.notice = Some(error.to_string()),
                    }
                    runtime.invalidate();
                }
                Update::Reject(request) => {
                    match runtime.workers.effect(move |cancel| async move {
                        tokio::task::spawn_blocking(move || request.run(&cancel))
                            .await
                            .map_err(io::Error::other)?
                            .map(|response| ReadResult::Reject(Box::new(response)))
                            .map_err(io::Error::other)
                    }) {
                        Ok(ticket) => app.reject_ticket = Some(ticket),
                        Err(error) => app.reject_failed(error),
                    }
                    runtime.invalidate();
                }
                Update::Round(request) => {
                    let storage = app.settings.storage.clone();
                    match runtime.workers.effect(move |cancel| async move {
                        tokio::task::spawn_blocking(move || request.run(storage, &cancel))
                            .await
                            .map_err(io::Error::other)?
                            .map(ReadResult::Round)
                            .map_err(io::Error::other)
                    }) {
                        Ok(ticket) => app.round_ticket = Some(ticket),
                        Err(error) => app.round_notice = Some(error.to_string()),
                    }
                    runtime.invalidate();
                }
                Update::Checkpoint(request) => {
                    let storage = app.settings.storage.clone();
                    match runtime.workers.effect(move |cancel| async move {
                        tokio::task::spawn_blocking(move || request.run(storage, &cancel))
                            .await
                            .map_err(io::Error::other)?
                            .map(ReadResult::Checkpoint)
                            .map_err(io::Error::other)
                    }) {
                        Ok(ticket) => app.checkpoint_ticket = Some(ticket),
                        Err(error) => app.checkpoint_notice = Some(error.to_string()),
                    }
                    runtime.invalidate();
                }
                Update::Editor(request) => {
                    if app.editor_ticket.is_some() {
                        app.explore.notice = Some("Opening editor…".into());
                        runtime.invalidate();
                    } else if app.settings.editor.is_some() {
                        let settings = app.settings.clone();
                        match runtime.workers.effect(move |cancel| async move {
                            adapter::editor::open(request, settings, cancel)
                                .await
                                .map(ReadResult::Editor)
                                .map_err(config_error)
                        }) {
                            Ok(ticket) => {
                                app.editor_ticket = Some(ticket);
                                app.explore.notice = Some("Opening editor…".into());
                            }
                            Err(error) => app.edit_finished(Err(error)),
                        }
                        runtime.invalidate();
                    } else {
                        input =
                            edit_in_foreground(&mut app, &mut terminal, input, &request, || {
                                request.run()
                            });
                        if request.draft {
                            runtime.invalidate();
                        } else {
                            request_repository(&mut app, &mut runtime, RepositoryRequest::Refresh);
                        }
                    }
                }

                Update::Checks => request_checks(&mut app, &mut runtime, true),
                Update::References => request_references(&mut app, &mut runtime),
                Update::InspectArtifact(id) => {
                    if let Some(view) = &app.repository {
                        let workspace = view.comparison.workspace.clone();
                        let image_preview = app.truecolor && app.colors_enabled;
                        let ticket = runtime.workers.read_blocking(ReadKind::Artifact, move |_| {
                            adapter::artifact::inspect(&workspace, id, image_preview)
                                .map(|view| ReadResult::Artifact(Box::new(view)))
                                .map_err(config_error)
                        });
                        app.artifacts.ticket = Some(ticket);
                        runtime.invalidate();
                    }
                }
                Update::OpenArtifact(workspace, id) => {
                    let path = workspace.root.clone();
                    let settings = app.settings.clone();
                    match runtime.workers.effect(move |cancel| async move {
                        let result = adapter::artifact::open(workspace, id, settings, cancel)
                            .await
                            .map_err(config_error);
                        Ok(ReadResult::ArtifactOpened(path, id, result))
                    }) {
                        Ok(ticket) => {
                            app.artifacts.open_ticket = Some(ticket);
                            app.artifacts.notice = Some("Opening artifact…".into());
                        }
                        Err(error) => app.artifacts.notice = Some(error.to_string()),
                    }
                    runtime.invalidate();
                }
                Update::Yank(text) => {
                    if let Err(error) = crossterm::execute!(
                        std::io::stdout(),
                        crossterm::clipboard::CopyToClipboard::to_clipboard_from(text)
                    ) {
                        app.explore.notice = Some(format!("Clipboard unavailable · {error}"));
                    }
                    runtime.invalidate();
                }
                Update::OpenLink(url) => {
                    let result = runtime.workers.effect(move |cancel| async move {
                        Ok(ReadResult::OpenLink(
                            adapter::checks::open_link(&url, &cancel).await,
                        ))
                    });
                    if let Err(error) = result {
                        app.checks.notice = Some(format!("Could not open check link · {error}"));
                        runtime.invalidate();
                    }
                }
                Update::ReloadConfig => request_config(
                    &mut app,
                    &mut runtime,
                    &sources,
                    &config_root,
                    directory_mode,
                ),
            },
            Ok(RuntimeEvent::Render) => {
                language_clients.sync(&mut app);
                if let Some(work) = app.offer_language() {
                    language_clients.request(&mut app, &mut runtime, work, &language_sender);
                }
                if let Update::Language(work) = app.occurrence_tick() {
                    language_clients.request(&mut app, &mut runtime, work, &language_sender);
                }
                app.capture_activity();
                app.note_result();
                if let Err(error) =
                    terminal.draw(|frame| app.set_hit_map(ui::draw_with_hits(frame, &app)))
                {
                    break if input_disconnected() || !io::stdout().is_terminal() {
                        Ok(())
                    } else {
                        Err(error)
                    };
                }
            }
            Ok(RuntimeEvent::InputClosed) => break Ok(()),
            Ok(RuntimeEvent::WorktreeChanged) => runtime.invalidate(),
            Ok(RuntimeEvent::PollConversation) => {
                match app.occurrence_tick() {
                    Update::Language(work) => {
                        language_clients.request(&mut app, &mut runtime, work, &language_sender)
                    }
                    Update::Redraw => runtime.invalidate(),
                    _ => {}
                }
                if app.chat.poll.is_none() {
                    request_conversation(&mut app, &mut runtime);
                }
                request_live_status(&mut app, &mut runtime);
                request_worktree_files(&mut app, &mut runtime);
                request_checks(&mut app, &mut runtime, false);
                if app.live_status.dashboard_dirty
                    && app.dashboard.ticket.is_none()
                    && matches!(app.modal, Some(app::Modal::Dashboard))
                {
                    request_dashboard(&mut app, &mut runtime);
                }
            }
            Ok(RuntimeEvent::Worker(completion)) => {
                if app.sessions.ticket == Some(completion.ticket) {
                    app.sessions.ticket = None;
                    let reply = completion.result.and_then(|result| match result {
                        ReadResult::WorkspaceSession(result) => Ok(*result),
                        _ => Err(io::Error::other("unexpected workspace session completion")),
                    });
                    if let Some(request) = app.finished_workspace_session(completion.ticket, reply)
                    {
                        request_repository(&mut app, &mut runtime, request);
                    }
                    runtime.invalidate();
                    continue;
                }
                if completion.lane == Lane::Read(ReadKind::Conversation) {
                    if app.chat.poll == Some(completion.ticket) {
                        app.chat.poll = None;
                        let reading = completion.result.and_then(|result| match result {
                            ReadResult::ConversationRead(reading) => Ok(*reading),
                            _ => Err(io::Error::other("unexpected conversation read")),
                        });
                        let reading = reading.map(|mut reading| {
                            if let Some(state) = reading.review.take()
                                && app.install_shared_review(completion.ticket, state)
                            {
                                runtime.invalidate();
                            }
                            reading
                        });
                        if app.conversation_read(reading) {
                            runtime.invalidate();
                        }
                    }
                    continue;
                }
                if completion.lane == Lane::Read(ReadKind::Checks) {
                    let outcome = completion.result.and_then(|result| match result {
                        ReadResult::Checks(runs) => Ok(runs),
                        _ => Err(io::Error::other("unexpected check completion")),
                    });
                    app.checks_finished(completion.ticket, outcome);
                    runtime.invalidate();
                    continue;
                }
                if completion.lane == Lane::Read(ReadKind::LiveStatus) {
                    let result = completion.result.and_then(|result| match result {
                        ReadResult::LiveStatus(status) => Ok(*status),
                        _ => Err(io::Error::other("unexpected live status completion")),
                    });
                    if app.live_status_finished(completion.ticket, result) {
                        runtime.invalidate();
                    }
                    continue;
                }
                if completion.lane == Lane::Read(ReadKind::Colors) {
                    app.colored();
                    runtime.invalidate();
                    continue;
                }
                if completion.lane == Lane::Read(ReadKind::AgentCheck) {
                    if let Ok(ReadResult::AgentCheck(agent, answer)) = completion.result {
                        app.agent_checked(agent, answer);
                        runtime.invalidate();
                    }
                    continue;
                }
                if completion.lane == Lane::Read(ReadKind::WorktreeFiles) {
                    let result = completion.result.and_then(|result| match result {
                        ReadResult::WorktreeFiles(reading) => Ok(reading),
                        _ => Err(io::Error::other("unexpected worktree files completion")),
                    });
                    if app.file_list_read(completion.ticket, result) {
                        runtime.invalidate();
                    }
                    continue;
                }
                match (completion.lane, completion.result) {
                    (Lane::Effect, Ok(ReadResult::OpenLink(Err(error)))) => {
                        let message = Some(format!("Could not open link · {error}"));
                        if matches!(app.modal, Some(app::Modal::References)) {
                            app.references.notice = message;
                        } else {
                            app.checks.notice = message;
                        }
                    }
                    (Lane::Read(ReadKind::References), result) => {
                        let outcome = result.and_then(|result| match result {
                            ReadResult::References(references) => Ok(references),
                            _ => Err(io::Error::other("unexpected references completion")),
                        });
                        app.references_finished(completion.ticket, outcome);
                    }
                    (Lane::Effect, Ok(ReadResult::ArtifactOpened(workspace, id, result))) => {
                        app.artifact_opened(completion.ticket, workspace, id, result);
                    }
                    (Lane::Read(ReadKind::Artifact), result) => {
                        let outcome = result.and_then(|result| match result {
                            ReadResult::Artifact(view) => Ok(*view),
                            _ => Err(io::Error::other("unexpected artifact completion")),
                        });
                        app.artifact_read(completion.ticket, outcome);
                    }
                    (Lane::Read(ReadKind::Dashboard), result) => {
                        let outcome = result.and_then(|result| match result {
                            ReadResult::Dashboard(dashboard) => Ok(*dashboard),
                            _ => Err(io::Error::other("unexpected dashboard completion")),
                        });
                        app.dashboard_finished(completion.ticket, outcome);
                    }
                    (Lane::Read(ReadKind::Refresh), Ok(ReadResult::Repository(view))) => {
                        let changed = view.as_ref().is_some_and(|view| {
                            view.comparison.workspace.root != config_root
                                || view.comparison.workspace.is_directory() != directory_mode
                        });
                        if changed && let Some(view) = &view {
                            config_root.clone_from(&view.comparison.workspace.root);
                            directory_mode = view.comparison.workspace.is_directory();
                            runtime.workers.cancel_read(ReadKind::Config);
                            terminal.mouse_capture(user_settings.mouse.capture)?;
                            app.configure_terminal(
                                user_settings.clone(),
                                truecolor,
                                indexed,
                                no_color,
                                dumb,
                            );
                            app.config_notice = None;
                            request_config(
                                &mut app,
                                &mut runtime,
                                &sources,
                                &config_root,
                                directory_mode,
                            );
                        }
                        let found = view.is_some();
                        app.scanned(Ok(view.map(|view| *view)));
                        if let Some(Update::Explore(request)) = app.finish_pending_jump() {
                            request_explore(&mut app, &mut runtime, request);
                        }
                        let arrival = app.dashboard_arrived(found);
                        if matches!(arrival, Some(Update::ConversationRefresh)) {
                            request_conversation(&mut app, &mut runtime);
                        }
                        if (arrival.is_none() && app.dashboard_startup())
                            || matches!(app.modal, Some(app::Modal::Dashboard))
                        {
                            request_dashboard(&mut app, &mut runtime);
                        }
                        if !changed {
                            app.continue_task();
                            app.continue_send();
                            continue_need(&mut app, &mut runtime);
                        }
                        if let Some(request) = app.expire_review_marks() {
                            request_directive(&mut app, &mut runtime, request);
                        }
                        let chosen = app.file_list_arrived();
                        if let Some(request) = chosen
                            .or_else(|| app.worktree_source())
                            .or_else(|| app.refresh_source())
                        {
                            request_explore(&mut app, &mut runtime, request);
                        }
                        if reconcile_after_scan.take() == Some(completion.ticket.workspace.session)
                        {
                            request_repository(&mut app, &mut runtime, RepositoryRequest::Refresh);
                        }
                    }
                    (Lane::Read(ReadKind::Refresh), Err(error)) => {
                        app.scanned(Err(error));
                        app.auxiliary.files.forget_target();
                        app.dashboard_arrived(false);
                        reconcile_after_scan = None;
                    }
                    (Lane::Read(ReadKind::Config), Ok(ReadResult::Config(loaded)))
                        if sources.needs_background(&loaded.effective, truecolor) =>
                    {
                        drop(input);
                        ask_background(&mut terminal, &mut sources, &mut late_answer);
                        input = EventStream::new();
                        request_config(
                            &mut app,
                            &mut runtime,
                            &sources,
                            &config_root,
                            directory_mode,
                        );
                    }
                    (Lane::Read(ReadKind::Config), Ok(ReadResult::Config(loaded))) => {
                        let lsp_changed =
                            app.settings.language_servers != loaded.effective.language_servers;
                        if lsp_changed {
                            app.language_servers_changed();
                        }
                        terminal.mouse_capture(loaded.effective.mouse.capture)?;
                        user_settings = loaded.user;
                        app.configure_terminal(
                            loaded.effective,
                            truecolor,
                            indexed,
                            no_color,
                            dumb,
                        );
                        if matches!(app.modal, Some(app::Modal::Dashboard)) {
                            request_dashboard(&mut app, &mut runtime);
                        }
                        app.config_notice = Some(if loaded.undecided {
                            config::UNTRUSTED_NOTICE.into()
                        } else if lsp_changed {
                            "Settings loaded. A running language server keeps its old ones.".into()
                        } else {
                            loaded.project_path.as_ref().map_or_else(
                                || "Settings loaded".into(),
                                |path| {
                                    format!("Settings loaded · {}", crate::vcs::display_path(path))
                                },
                            )
                        });
                        app.continue_task();
                        app.continue_send();
                        continue_need(&mut app, &mut runtime);
                    }
                    (Lane::Read(ReadKind::Config), Err(error)) => {
                        app.config_notice = Some(config::KEPT_NOTICE.into());
                        app.modal = Some(app::Modal::ConfigError {
                            message: error.to_string(),
                        });
                    }
                    (Lane::Effect, Ok(ReadResult::Directive(result))) => {
                        if app.finish_directive(completion.ticket, result.outcome, result.draft) {
                            if runtime.workers.reading(ReadKind::Refresh) {
                                // A refresh uses the installed endpoint. Wait for the
                                // explicitly requested endpoint before reconciling.
                                reconcile_after_scan = Some(completion.ticket.workspace.session);
                            } else {
                                request_repository(
                                    &mut app,
                                    &mut runtime,
                                    RepositoryRequest::Refresh,
                                );
                            }
                        }
                    }
                    (Lane::Effect, result) if app.chat.effect == Some(completion.ticket) => {
                        let outcome = result.and_then(|result| match result {
                            ReadResult::ConversationWrite(receipt) => Ok(receipt),
                            _ => Err(io::Error::other("unexpected conversation write")),
                        });
                        app.conversation_finish(completion.ticket, outcome);
                        request_conversation(&mut app, &mut runtime);
                    }
                    (Lane::Read(ReadKind::Tracker) | Lane::Effect, result)
                        if app.tracker.ticket == Some(completion.ticket) =>
                    {
                        let result = result.and_then(|result| match result {
                            ReadResult::Tracker(result) => Ok(*result),
                            _ => Err(io::Error::other("unexpected tracker result")),
                        });
                        let wrote_link = matches!(result, Ok(app::tracker::Response::Link { .. }));
                        app.finish_tracker(Some(completion.ticket), result);
                        if wrote_link && runtime.workers.reading(ReadKind::Refresh) {
                            reconcile_after_scan = Some(completion.ticket.workspace.session);
                        }
                    }
                    (Lane::Effect, result)
                        if app.worktree_task_ticket == Some(completion.ticket) =>
                    {
                        let (outcome, form) = match result {
                            Ok(ReadResult::WorktreeTask(result)) => {
                                let (outcome, form) = *result;
                                (outcome, Some(form))
                            }
                            Ok(_) => (
                                Err(io::Error::other("unexpected worktree creation completion")),
                                None,
                            ),
                            Err(error) => (Err(error), None),
                        };
                        if let Some(request) =
                            app.finish_worktree_task(completion.ticket, outcome, form)
                        {
                            request_repository(&mut app, &mut runtime, request);
                        }
                    }
                    (Lane::Effect, result) if app.editor_ticket == Some(completion.ticket) => {
                        if app.accept_editor_result(completion.ticket) {
                            match result {
                                Ok(ReadResult::Editor(adapter::editor::Opened::Foreground(
                                    editor,
                                ))) => {
                                    input = edit_in_foreground(
                                        &mut app,
                                        &mut terminal,
                                        input,
                                        &editor.request,
                                        || editor.run(),
                                    );
                                    if editor.request.draft {
                                        runtime.invalidate();
                                    } else {
                                        request_repository(
                                            &mut app,
                                            &mut runtime,
                                            RepositoryRequest::Refresh,
                                        );
                                    }
                                }
                                Ok(ReadResult::Editor(adapter::editor::Opened::Detached {
                                    destination,
                                    completed,
                                    draft,
                                })) => {
                                    app.edit_finished(Ok(()));
                                    if completed && draft {
                                        app.import_external_draft();
                                    }
                                    if completed && !draft {
                                        request_repository(
                                            &mut app,
                                            &mut runtime,
                                            RepositoryRequest::Refresh,
                                        );
                                    } else if !completed {
                                        app.explore.notice =
                                            Some(format!("{destination} · editor launch accepted"));
                                    }
                                    runtime.invalidate();
                                }
                                Err(error) => app.edit_finished(Err(error)),
                                _ => app.edit_finished(Err(io::Error::other(
                                    "unexpected editor completion",
                                ))),
                            }
                        }
                    }
                    (Lane::Effect, result) if app.launch_ticket == Some(completion.ticket) => {
                        let outcome = result.and_then(|result| match result {
                            ReadResult::AgentLaunch(response) => Ok(*response),
                            _ => Err(io::Error::other("unexpected agent launch completion")),
                        });
                        let refresh = !matches!(&outcome, Ok(app::launch::Response::Preview(_)));
                        app.finish_launch(completion.ticket, outcome);
                        if refresh {
                            request_repository(&mut app, &mut runtime, RepositoryRequest::Refresh);
                        }
                    }
                    (Lane::Effect, result) if app.binding_ticket == Some(completion.ticket) => {
                        let outcome = result.and_then(|result| match result {
                            ReadResult::Binding(outcome) => *outcome,
                            _ => Err(io::Error::other("unexpected agent binding completion")),
                        });
                        if app.finish_binding(outcome) {
                            request_repository(&mut app, &mut runtime, RepositoryRequest::Refresh);
                        }
                    }
                    (Lane::Effect, result) if app.handoff_check == Some(completion.ticket) => {
                        app.finish_handoff_contents(result.and_then(|result| match result {
                            ReadResult::Handoff(result) => result.outcome,
                            _ => Err(io::Error::other("unexpected handoff completion")),
                        }));
                    }
                    (Lane::Effect, result) if app.handoff_ticket == Some(completion.ticket) => {
                        let (outcome, draft) = match result {
                            Ok(ReadResult::Handoff(result)) => (result.outcome, result.draft),
                            Ok(_) => (Err(io::Error::other("unexpected handoff completion")), None),
                            Err(error) => (Err(error), None),
                        };
                        if app.finish_handoff(outcome, draft) {
                            request_repository(&mut app, &mut runtime, RepositoryRequest::Refresh);
                        }
                    }
                    (Lane::Effect, result) if app.reject_ticket == Some(completion.ticket) => {
                        let outcome = result.and_then(|result| match result {
                            ReadResult::Reject(response) => Ok(*response),
                            _ => Err(io::Error::other("unexpected reverse patch completion")),
                        });
                        if app.finish_reject(completion.ticket, outcome) {
                            if runtime.workers.reading(ReadKind::Refresh) {
                                reconcile_after_scan = Some(completion.ticket.workspace.session);
                            } else {
                                request_repository(
                                    &mut app,
                                    &mut runtime,
                                    RepositoryRequest::Refresh,
                                );
                            }
                        }
                    }
                    (Lane::Effect, result) if app.round_ticket == Some(completion.ticket) => {
                        let outcome = result.and_then(|result| match result {
                            ReadResult::Round(finished) => Ok(finished),
                            _ => Err(io::Error::other("unexpected round completion")),
                        });
                        if let Some(request) = app.finish_round(completion.ticket, outcome) {
                            request_repository(&mut app, &mut runtime, request);
                        }
                    }
                    (Lane::Effect, result) if app.checkpoint_ticket == Some(completion.ticket) => {
                        let outcome = result.and_then(|result| match result {
                            ReadResult::Checkpoint(id) => Ok(id),
                            _ => Err(io::Error::other("unexpected checkpoint completion")),
                        });
                        let checkpoint = outcome.as_ref().ok().copied();
                        if app.finish_checkpoint(completion.ticket, outcome) {
                            let request = if directory_mode {
                                RepositoryRequest::Checkpoint(
                                    checkpoint.expect("successful checkpoint"),
                                )
                            } else {
                                RepositoryRequest::Refresh
                            };
                            request_repository(&mut app, &mut runtime, request);
                        }
                    }
                    (Lane::Read(ReadKind::Picker), result) => match result {
                        Ok(ReadResult::SymbolQuery(id))
                            if app
                                .search
                                .picker
                                .as_ref()
                                .is_some_and(|picker| picker.id == id) =>
                        {
                            match app.search_symbols() {
                                Update::Language(work) => language_clients.request(
                                    &mut app,
                                    &mut runtime,
                                    work,
                                    &language_sender,
                                ),
                                Update::Search(search::Work::Query) => {
                                    request_picker_query(&mut app, &mut runtime, &picker_sender)
                                }
                                update => apply_search_result(&mut app, &mut runtime, update),
                            }
                        }
                        Err(error) => {
                            if let Some(picker) = &mut app.search.picker {
                                picker.status = search::Status::Error(error.to_string());
                            }
                        }
                        _ => {}
                    },
                    (Lane::Read(ReadKind::LanguagePlan), Ok(ReadResult::LanguageResume(plans))) => {
                        app.resume_languages(completion.ticket, plans)
                    }
                    (Lane::Effect, Ok(ReadResult::LanguageStopped(Err(error)))) => {
                        app.language.notice = Some(format!(
                            "The language servers will start again next time · {error}"
                        ));
                    }
                    (Lane::Effect, Ok(ReadResult::LanguageStopped(Ok(())))) => {}
                    (Lane::Read(ReadKind::LanguagePlan), result) => {
                        let outcome = result.and_then(|result| match result {
                            ReadResult::LanguagePlan(plan, choice) => Ok((plan, choice)),
                            _ => Err(io::Error::other(
                                "unexpected language-server plan completion",
                            )),
                        });
                        match app.prepared_language(completion.ticket, outcome) {
                            Update::Language(work) => language_clients.request(
                                &mut app,
                                &mut runtime,
                                work,
                                &language_sender,
                            ),
                            update => apply_search_result(&mut app, &mut runtime, update),
                        }
                    }
                    (Lane::Effect, Ok(ReadResult::LanguageChoice(outcome))) => {
                        match app.prepared_language(completion.ticket, outcome) {
                            Update::Language(work) => language_clients.request(
                                &mut app,
                                &mut runtime,
                                work,
                                &language_sender,
                            ),
                            update => apply_search_result(&mut app, &mut runtime, update),
                        }
                    }
                    (Lane::Read(ReadKind::PickerPreview), result) => {
                        let preview = result.and_then(|result| match result {
                            ReadResult::PickerPreview(preview) => Ok(*preview),
                            _ => Err(io::Error::other("unexpected picker preview completion")),
                        });
                        app.finish_picker_preview(completion.ticket, preview);
                    }
                    (lane @ (Lane::Read(ReadKind::Search) | Lane::Effect), result) => {
                        let outcome = result.and_then(|result| match result {
                            ReadResult::Explore(response) => Ok(*response),
                            _ => Err(io::Error::other("unexpected Explore completion")),
                        });
                        app.finish_explore(completion.ticket, lane == Lane::Effect, outcome);
                    }
                    _ => {}
                }
                runtime.invalidate();
            }
            Err(_) if input_disconnected() => break Ok(()),
            Err(error) => break Err(error),
        }
    };

    drop(input);
    drop(terminal);
    drop(language_receiver);
    language_clients.shutdown().await;
    // Finish accepted pin writes even if their view is no longer visible.
    let _ = runtime.workers.shutdown().await;
    app.remember_worktree();
    let saved_session = app.saved_workspace_session();
    let navigation = app.navigation;
    if let Err(error) = tokio::task::spawn_blocking(move || match saved_session? {
        Some(saved) => saved.save(),
        None => navigation.save(),
    })
    .await
    .map_err(anyhow::Error::from)
    .and_then(|saved| saved)
    {
        eprintln!("Could not save worktree navigation: {error:#}");
    }
    result
}

fn ask_background(terminal: &mut TerminalSession, sources: &mut Sources, late: &mut LateAnswer) {
    sources.background = terminal.background();
    if sources.background == config::Background::Unknown {
        late.expect();
    }
}

fn edit_in_foreground(
    app: &mut App,
    terminal: &mut TerminalSession,
    input: EventStream,
    request: &app::explore::EditorRequest,
    run: impl FnOnce() -> io::Result<()>,
) -> EventStream {
    drop(input);
    let storage = app.settings.storage.clone();
    let before = (storage.observe_editor && !request.draft)
        .then(|| request.observe(storage.capture.file_bytes));
    let edited = terminal.suspend(run);
    if let Some(before) = before
        && let Some(view) = &app.repository
    {
        match before
            .map_err(anyhow::Error::from)
            .and_then(|before| request.finish_observation(&view.git_base, before, &storage))
        {
            Ok(Some(window)) => {
                app.checkpoint_notice = Some(format!(
                    "Observed editor-window changes · #{} → #{}",
                    window.before, window.after
                ));
            }
            Ok(None) => {}
            Err(error) => {
                app.checkpoint_notice = Some(format!("Editor evidence unavailable: {error:#}"))
            }
        }
    }
    let input = EventStream::new();
    if let Ok(size) = terminal.size() {
        app.handle(crossterm::event::Event::Resize(size.width, size.height));
    }
    let import = request.draft && edited.is_ok();
    app.edit_finished(edited);
    if import {
        app.import_external_draft();
    }
    input
}

async fn wait_input_deadline(deadline: Option<tokio::time::Instant>) {
    if let Some(deadline) = deadline {
        tokio::time::sleep_until(deadline).await;
    } else {
        std::future::pending::<()>().await;
    }
}

fn request_directive(
    app: &mut App,
    runtime: &mut Runtime<ReadResult>,
    request: directives::Request,
) {
    if let Some(view) = &app.repository {
        let comparison = std::sync::Arc::clone(&view.comparison);
        let session_base = view.git_base.clone();
        let draft = match &request {
            directives::Request::Save(draft) => Some(draft.clone()),
            _ => None,
        };
        let recovery = draft.clone();
        if let Err(error) = runtime.workers.effect(move |cancel| async move {
            let outcome = tokio::task::spawn_blocking(move || {
                request.run(&comparison, &session_base, &cancel)
            })
            .await
            .map_err(io::Error::other)
            .and_then(|result| result);
            Ok(ReadResult::Directive(Box::new(DirectiveCompletion {
                outcome,
                draft,
            })))
        }) {
            app.directive_write_failed(error, recovery);
        }
    }
    runtime.invalidate();
}

fn request_explore(app: &mut App, runtime: &mut Runtime<ReadResult>, request: ExploreRequest) {
    let Some(context) = app.explore_context() else {
        return;
    };
    let run = move |request, cancel: CancellationToken| {
        App::run_explore(request, context, &cancel)
            .map(|response| ReadResult::Explore(Box::new(response)))
    };
    if request.is_ordered() {
        // A basket read observes every pin action already queued by the UI.
        let basket = matches!(request, ExploreRequest::Basket);
        match runtime.workers.effect(move |cancel| async move {
            tokio::task::spawn_blocking(move || run(request, cancel))
                .await
                .map_err(io::Error::other)?
        }) {
            Ok(ticket) if basket => app.explore.basket_read = Some(ticket),
            Ok(_) => {}
            Err(error) => app.explore.notice = Some(error.to_string()),
        }
    } else {
        app.explore.read_navigation = request.navigation();
        app.explore.read = Some(
            runtime
                .workers
                .read_blocking(ReadKind::Search, move |cancel| run(request, cancel)),
        );
    }
    runtime.invalidate();
}

fn apply_search_result(app: &mut App, runtime: &mut Runtime<ReadResult>, update: Update) {
    match update {
        Update::Search(search::Work::Preview) => request_picker_preview(app, runtime),
        Update::Explore(request) => request_explore(app, runtime, request),
        Update::Directive(request) => request_directive(app, runtime, request),
        Update::Unchanged => {}
        _ => runtime.invalidate(),
    }
}

enum ServiceClient {
    Local(lsp::Client),
    Shared(daemon::language::Client),
}

impl ServiceClient {
    fn send(&self, intent: lsp::Intent) -> io::Result<()> {
        match self {
            Self::Local(client) => client.send(intent),
            Self::Shared(client) => client.send(intent),
        }
    }
    fn cancel(&self) {
        match self {
            Self::Local(client) => client.cancel(),
            Self::Shared(client) => client.cancel(),
        }
    }
    async fn stop(self) {
        match self {
            Self::Local(client) => client.stop().await,
            Self::Shared(client) => client.stop().await,
        }
    }
}

#[derive(Default)]
struct LanguageClients {
    clients: BTreeMap<u64, ServiceClient>,
    reaping: tokio::task::JoinSet<()>,
}

impl LanguageClients {
    fn request(
        &mut self,
        app: &mut App,
        runtime: &mut Runtime<ReadResult>,
        work: language::Work,
        events: &tokio::sync::mpsc::Sender<lsp::Event>,
    ) {
        match work {
            language::Work::Prepare => {
                if let Some(plan) = app.language.preparation.take() {
                    let automatic = app.language.is_automatic();
                    app.language.ticket = Some(runtime.workers.read_blocking(
                        ReadKind::LanguagePlan,
                        move |cancel| {
                            let plan = lsp::Plan::prepare(
                                plan.workspace,
                                plan.id,
                                plan.entry,
                                &plan.path,
                                &cancel,
                            )
                            .map_err(io::Error::other)?;
                            let choice = store::Store::open(&plan.workspace)
                                .and_then(|store| {
                                    let (root, id) = (&plan.key.root, &plan.key.id);
                                    let digest = plan.approval_digest()?;
                                    let choice = store.language_choice(root, id, &digest)?;
                                    // A stopped server waits until somebody asks for it.
                                    let waits = automatic && !store.language_running(root, id)?;
                                    Ok(choice.map(|allowed| allowed && !waits))
                                })
                                .map_err(io::Error::other)?;
                            Ok(ReadResult::LanguagePlan(Box::new(plan), choice))
                        },
                    ));
                }
            }
            language::Work::Remember => {
                if let Some((plan, choice)) = app.language.remember.take() {
                    let result = runtime.workers.effect(move |_| async move {
                        let outcome = tokio::task::spawn_blocking(move || {
                            store::Store::open(&plan.workspace)
                                .and_then(|store| {
                                    store.remember_language_choice(
                                        &plan.key.root,
                                        &plan.key.id,
                                        &plan.approval_digest()?,
                                        choice,
                                    )
                                })
                                .map_err(io::Error::other)?;
                            Ok((plan, Some(choice)))
                        })
                        .await
                        .map_err(io::Error::other)
                        .and_then(|result| result);
                        Ok(ReadResult::LanguageChoice(outcome))
                    });
                    match result {
                        Ok(ticket) => app.language.ticket = Some(ticket),
                        Err(error) => app.language_choice_failed(error),
                    }
                }
            }
            language::Work::Start => {
                if let Some((id, plan)) = app.language.launch.take() {
                    let client = if plan.workspace.script.is_none() {
                        ServiceClient::Shared(daemon::language::Client::start(
                            id,
                            plan,
                            events.clone(),
                        ))
                    } else {
                        ServiceClient::Local(lsp::Client::start(id, plan, events.clone()))
                    };
                    self.clients.insert(id, client);
                }
            }
            language::Work::Send => {
                if let Some((id, intent)) = app.language.send.take()
                    && let Err(error) = self.send(id, intent)
                {
                    let update = app.language_send_failed(error);
                    apply_search_result(app, runtime, update);
                }
            }
            language::Work::Resume => {
                if let Some(resume) = app.language.resume.take() {
                    app.language.ticket = Some(runtime.workers.read_blocking(
                        ReadKind::LanguagePlan,
                        // The question about a server comes with its files.
                        move |cancel| {
                            Ok(ReadResult::LanguageResume(
                                resume.plans(&cancel).unwrap_or_default(),
                            ))
                        },
                    ));
                }
            }
            language::Work::Stop => {
                if let Some(workspace) = app.language.stop.take() {
                    let saved = runtime.workers.effect(move |_| async move {
                        let saved = tokio::task::spawn_blocking(move || {
                            store::Store::open(&workspace)
                                .and_then(|store| store.stop_languages())
                                .map_err(io::Error::other)
                        });
                        let saved = saved.await.map_err(io::Error::other);
                        Ok(ReadResult::LanguageStopped(saved.and_then(|saved| saved)))
                    });
                    if let Err(error) = saved {
                        app.language.notice = Some(error.to_string());
                    }
                }
                self.sync(app);
            }
        }
        runtime.invalidate();
    }

    fn send(&self, id: u64, intent: lsp::Intent) -> io::Result<()> {
        self.clients
            .get(&id)
            .ok_or_else(|| io::Error::other("Language server is stopped"))?
            .send(intent)
    }

    fn sync(&mut self, app: &mut App) {
        app.forget_stale_language_clients();
        let wanted = app
            .language_client_ids()
            .collect::<std::collections::BTreeSet<_>>();
        let mut obsolete = self.clients.extract_if(.., |id, _| !wanted.contains(id));
        for (_, client) in &mut obsolete {
            client.cancel();
            self.reaping.spawn(client.stop());
        }
        while self.reaping.try_join_next().is_some() {}
        if let Some(id) = app.obsolete_language_query() {
            let _ = self.send(id, lsp::Intent::Cancel);
        }
        if let Some((id, document)) = app.language_sync()
            && self.send(id, lsp::Intent::Sync(document)).is_err()
        {
            app.retry_language_sync(id);
        }
    }

    async fn shutdown(mut self) {
        for client in self.clients.into_values() {
            client.cancel();
            self.reaping.spawn(client.stop());
        }
        while self.reaping.join_next().await.is_some() {}
    }
}

fn request_picker_query(
    app: &mut App,
    runtime: &mut Runtime<ReadResult>,
    sender: &tokio::sync::mpsc::UnboundedSender<search::Batch>,
) {
    runtime.workers.cancel_read(ReadKind::PickerPreview);
    if let Some((query, lifetime)) = app.picker_query() {
        if matches!(
            query.scope,
            search::Scope::Symbols | search::Scope::DocumentSymbols
        ) {
            runtime.workers.read(ReadKind::Picker, move |cancel| async move {
                                tokio::select! {
                                    () = tokio::time::sleep(Duration::from_millis(100)) => Ok(ReadResult::SymbolQuery(query.id)),
                                    () = cancel.cancelled() => Err(io::ErrorKind::Interrupted.into()),
                                }
                            });
            runtime.invalidate();
            return;
        }
        let sender = sender.clone();
        // The modal cancels queries on close, and the worker lane
        // cancels them when the workspace changes.
        runtime
            .workers
            .read(ReadKind::Picker, move |cancel| async move {
                let task_cancel = lifetime.clone();
                let mut job = tokio::task::spawn_blocking(move || {
                    search::run(query, &task_cancel, |batch| {
                        let _ = sender.send(batch);
                    });
                });
                tokio::select! {
                    result = &mut job => result.map_err(io::Error::other)?,
                    () = cancel.cancelled() => {
                        lifetime.cancel();
                        job.await.map_err(io::Error::other)?;
                    }
                }
                Ok(ReadResult::Picker)
            });
    }
    runtime.invalidate();
}

fn request_picker_preview(app: &mut App, runtime: &mut Runtime<ReadResult>) {
    if let Some(request) = app.picker_preview() {
        let ticket = runtime
            .workers
            .read_blocking(ReadKind::PickerPreview, move |cancel| {
                request
                    .run(&cancel)
                    .map(|preview| ReadResult::PickerPreview(Box::new(preview)))
            });
        app.set_picker_preview_ticket(ticket);
    }
    runtime.invalidate();
}

fn request_conversation(app: &mut App, runtime: &mut Runtime<ReadResult>) {
    if let Some((workspace, view)) = app.conversation_poll()
        && let Some(repository) = &app.repository
    {
        let comparison = std::sync::Arc::clone(&repository.comparison);
        let version = app.directives.version;
        let generation = repository.review.generation;
        let previous = if app.chat.thread_generation == Some(generation) {
            app.chat.source_threads.clone()
        } else {
            Vec::new()
        };
        let ticket = runtime
            .workers
            .read_blocking(ReadKind::Conversation, move |cancel| {
                let mut reading =
                    conversations::read(&workspace, view).map_err(io::Error::other)?;
                if let Some(store) = store::Store::existing(&workspace).map_err(io::Error::other)?
                    && let Some(session) = store
                        .session(store::DEFAULT_SESSION)
                        .map_err(io::Error::other)?
                    && Some(session.version) != version
                {
                    reading.review = Some(directives::State::from_session(
                        &comparison,
                        session,
                        &cancel,
                    ));
                }
                reading.projected = Some(directives::project_threads(
                    &comparison,
                    reading.list.as_deref().unwrap_or_default(),
                    &previous,
                    &cancel,
                ));
                if let conversations::View::Thread { id, .. } = view {
                    let candidates = reading
                        .projected
                        .as_ref()
                        .and_then(|threads| {
                            threads.iter().find(|thread| {
                                thread.preview.thread.id == id
                                    && (thread.attached.is_none() || thread.rewritten)
                            })
                        })
                        .map_or_else(Vec::new, |thread| {
                            directives::thread_candidates(
                                &comparison,
                                &thread.preview.thread,
                                &cancel,
                            )
                        });
                    reading.candidates = Some((id, candidates));
                }
                reading.thread_generation = Some(generation);
                Ok(ReadResult::ConversationRead(Box::new(reading)))
            });
        app.chat.poll = Some(ticket);
    }
}

fn request_references(app: &mut App, runtime: &mut Runtime<ReadResult>) {
    if let Some(view) = &app.repository {
        let workspace = view.comparison.workspace.clone();
        let ticket = runtime
            .workers
            .read_blocking(ReadKind::References, move |_| {
                app::references::read(&workspace)
                    .map(ReadResult::References)
                    .map_err(config_error)
            });
        app.references.ticket = Some(ticket);
        app.references.notice = Some("Reading references…".into());
        runtime.invalidate();
    }
}

fn request_checks(app: &mut App, runtime: &mut Runtime<ReadResult>, force: bool) {
    if let Some(job) = app.checks_job(force) {
        let ticket = runtime
            .workers
            .read(ReadKind::Checks, move |cancel| async move {
                adapter::checks::fetch(
                    job.workspace,
                    job.provider,
                    job.endpoint,
                    job.settings,
                    cancel,
                )
                .await
                .map(ReadResult::Checks)
                .map_err(config_error)
            });
        app.checks.ticket = Some(ticket);
        runtime.invalidate();
    }
}

fn continue_need(app: &mut App, runtime: &mut Runtime<ReadResult>) {
    match app.continue_need() {
        Some(Update::ConversationRefresh) => request_conversation(app, runtime),
        Some(Update::Handoff(request)) => request_handoff(app, runtime, *request),
        _ => {}
    }
}

fn request_live_status(app: &mut App, runtime: &mut Runtime<ReadResult>) {
    if let Some(job) = app.live_status_job(std::time::Instant::now()) {
        let ticket = runtime
            .workers
            .read_blocking(ReadKind::LiveStatus, move |cancel| {
                job.run(&cancel)
                    .map(|view| ReadResult::LiveStatus(Box::new(view)))
            });
        app.live_status.ticket = Some(ticket);
    }
}

fn request_worktree_files(app: &mut App, runtime: &mut Runtime<ReadResult>) {
    if let Some(job) = app.file_list_job(std::time::Instant::now()) {
        let ticket = runtime
            .workers
            .read_blocking(ReadKind::WorktreeFiles, move |cancel| {
                job.run(&cancel).map(ReadResult::WorktreeFiles)
            });
        app.auxiliary.files.ticket = Some(ticket);
    }
}

fn request_dashboard(app: &mut App, runtime: &mut Runtime<ReadResult>) {
    if let Some(job) = app.dashboard_job() {
        let ticket = runtime
            .workers
            .read_blocking(ReadKind::Dashboard, move |cancel| {
                job.run(&cancel)
                    .map(|result| ReadResult::Dashboard(Box::new(result)))
                    .map_err(config_error)
            });
        app.dashboard.ticket = Some(ticket);
    }
    runtime.invalidate();
}

fn request_handoff(
    app: &mut App,
    runtime: &mut Runtime<ReadResult>,
    request: app::handoff::Request,
) {
    let settings = app.settings.clone();
    let look = matches!(request, app::handoff::Request::Contents { .. });
    let draft = request.draft();
    let retry = draft.clone();
    let started = runtime.workers.effect(move |cancel| async move {
        let outcome = request
            .run(settings, cancel)
            .await
            .map_err(io::Error::other);
        Ok(ReadResult::Handoff(Box::new(HandoffCompletion {
            outcome,
            draft,
        })))
    });
    match started {
        Ok(ticket) if look => app.handoff_check = Some(ticket),
        Ok(ticket) => app.handoff_ticket = Some(ticket),
        Err(error) if look => app.finish_handoff_contents(Err(error)),
        Err(error) => {
            app.finish_handoff(Err(error), retry);
        }
    }
    runtime.invalidate();
}

fn request_repository(
    app: &mut App,
    runtime: &mut Runtime<ReadResult>,
    request: RepositoryRequest,
) {
    match app.scan(request) {
        Ok((scan, workspace)) => {
            runtime.workers.set_workspace(workspace);
            app.chat.poll = None;
            app.live_status.ticket = None;
            app.auxiliary.files.ticket = None;
            app.checks.ticket = None;
            app.references.ticket = None;
            app.artifacts.ticket = None;
            let settings = app.settings.clone();
            runtime
                .workers
                .read_blocking(ReadKind::Refresh, move |cancel| {
                    scan.load(workspace, &settings, &cancel)
                        .map(|view| ReadResult::Repository(view.map(Box::new)))
                });
        }
        Err(error) => app.scanned(Err(error)),
    }
    runtime.invalidate();
}

fn request_config(
    app: &mut App,
    runtime: &mut Runtime<ReadResult>,
    sources: &Sources,
    root: &std::path::Path,
    directory: bool,
) {
    let sources = sources.clone();
    let root = root.to_owned();
    app.config_notice = Some("Reading settings…".into());
    runtime
        .workers
        .read_blocking(ReadKind::Config, move |cancel| {
            sources
                .load_pair_for(&root, directory, &cancel)
                .map(|loaded| ReadResult::Config(Box::new(loaded)))
                .map_err(config_error)
        });
    runtime.invalidate();
}

/// Ask about an undecided workspace config before the terminal UI starts.
fn ask_trust(
    sources: &Sources,
    root: &std::path::Path,
    directory: bool,
    cancel: &CancellationToken,
) -> io::Result<()> {
    use std::io::Write as _;

    if !io::stdin().is_terminal()
        || !io::stdout().is_terminal()
        || !sources.needs_trust(root, directory)
    {
        return Ok(());
    }
    let mut output = io::stdout();
    let review = match sources.review_trust(root, directory, cancel) {
        Ok(review) => review,
        Err(error) => {
            // The workspace config stays unused. The UI repeats that it needs review.
            writeln!(output, "Cannot review the workspace config: {error:#}")?;
            return Ok(());
        }
    };
    write!(
        output,
        "{review}Trust it for this project and its linked worktrees?\n\
         [y] trust  [n] never for this version  [Enter] not now: "
    )?;
    output.flush()?;
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    match answer.trim() {
        "y" | "Y" | "yes" => review.decide(true).map_err(config_error),
        "n" | "N" | "no" => review.decide(false).map_err(config_error),
        _ => Ok(()),
    }
}

fn config_error(error: anyhow::Error) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("{error:#}"))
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
