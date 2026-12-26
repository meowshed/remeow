// SPDX-FileCopyrightText: 2026 ReMeow contributors
// SPDX-License-Identifier: Apache-2.0

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{Terminal, backend::TestBackend};
use tokio_util::sync::CancellationToken;

use super::*;
use crate::{
    config::{Command, Options, Sources},
    review::Review,
    vcs::{
        BackendId, Baseline, Change, ChangeKind, Comparison, Content, FileMode, FileVersion,
        Provenance, Workspace, WorkspaceId, WorkspaceLocation,
    },
};

fn review_app() -> App {
    let mut app = App::new("/demo", 100, 19);
    user_config(&mut app, "settings = config()");
    let version = |text: &str| FileVersion {
        mode: Some(FileMode::Regular),
        content: Content::Text(Arc::from(text.as_bytes())),
    };
    let changes = (0..20)
        .map(|index| Change {
            path: format!("code-{index:02}.rs").into(),
            renamed_from: None,
            kind: ChangeKind::Modified,
            base: Some(version("shared\nold\ncontext\n")),
            index: None,
            working: Some(version("shared\n東京\ncontext\n")),
            provenance: Provenance::default(),
        })
        .collect();
    let comparison = Comparison {
        workspace: Workspace {
            id: WorkspaceId {
                backend: BackendId("git".into()),
                identity: "/demo/.git".into(),
            },
            root: "/demo".into(),
            script: None,
        },
        base: Baseline {
            label: "HEAD".into(),
            revision: None,
        },
        head: None,
        target: None,
        changes,
        ignored: Vec::new(),
    };
    let review = Review::build(
        &comparison,
        WorkspaceVersion::default(),
        &CancellationToken::new(),
    )
    .unwrap();
    let worktree = |path: &str, available| WorkspaceLocation {
        root: PathBuf::from(path),
        branch: None,
        available,
        locked: false,
    };
    app.scanned(Ok(Some(RepositoryView {
        git_base: comparison.base.clone(),
        seen: std::sync::Arc::default(),
        notice: None,
        checkpoint: None,
        checkpoints: Vec::new(),
        previous_handoff: None,
        latest_delivery: None,
        latest_round: None,
        pending_launch: None,
        comparison: comparison.into(),
        review: review.into(),
        project: None,
        refs: vec!["feature/one".into(), "feature/two".into()],
        commits: Vec::new(),
        files: Default::default(),
        watch: None,
        directives: None,
        protections: Vec::new(),
        binding: None,
        linked_task: None,
        worktrees: vec![
            worktree("/demo", true),
            worktree("/demo/other tree", true),
            worktree("/demo/unavailable", false),
        ],
    })));
    app
}

fn input(app: &mut App, code: KeyCode, modifiers: KeyModifiers, now: Instant) -> Update {
    app.handle_at(Event::Key(KeyEvent::new(code, modifiers)), now)
}

fn press(app: &mut App, ch: char) -> Update {
    input(app, KeyCode::Char(ch), KeyModifiers::NONE, Instant::now())
}

fn named(app: &mut App, command: &str) -> Update {
    press(app, ':');
    app.handle(Event::Paste(command.into()));
    input(app, KeyCode::Enter, KeyModifiers::NONE, Instant::now())
}

fn mouse(app: &mut App, kind: MouseEventKind, column: u16, row: u16) -> Update {
    app.handle(Event::Mouse(MouseEvent {
        kind,
        column,
        row,
        modifiers: KeyModifiers::NONE,
    }))
}

fn render_buffer(app: &mut App) -> ratatui::buffer::Buffer {
    let mut terminal = Terminal::new(TestBackend::new(app.width, app.height)).unwrap();
    terminal
        .draw(|frame| app.set_hit_map(crate::ui::draw_with_hits(frame, app)))
        .unwrap();
    terminal.backend().buffer().clone()
}

fn render(app: &mut App) -> String {
    render_buffer(app)
        .content()
        .iter()
        .map(|cell| cell.symbol())
        .collect()
}

fn rows_of(app: &mut App) -> Vec<String> {
    let width = usize::from(app.width);
    render_buffer(app)
        .content()
        .chunks(width)
        .map(|cells| cells.iter().map(|cell| cell.symbol()).collect())
        .collect()
}

fn click_dialog_row(app: &mut App, label: &str) -> Update {
    let row = render_buffer(app)
        .content()
        .chunks(usize::from(app.width))
        .position(|cells| {
            cells
                .iter()
                .map(|cell| cell.symbol())
                .collect::<String>()
                .contains(label)
        })
        .unwrap_or_else(|| panic!("Dialog row is missing: {label}"));
    mouse(
        app,
        MouseEventKind::Down(MouseButton::Left),
        app.width / 2,
        row as u16,
    )
}

/// Click a button that shares its row with others.
fn click_text(app: &mut App, label: &str) -> Update {
    let width = usize::from(app.width);
    let buffer = render_buffer(app);
    let (row, column) = buffer
        .content()
        .chunks(width)
        .enumerate()
        .find_map(|(row, cells)| {
            let text: Vec<_> = cells.iter().map(|cell| cell.symbol()).collect();
            (0..width)
                .find(|&column| text[column..].concat().starts_with(label))
                .map(|column| (row, column))
        })
        .unwrap_or_else(|| panic!("{label} is not visible"));
    mouse(
        app,
        MouseEventKind::Down(MouseButton::Left),
        column as u16 + 1,
        row as u16,
    )
}

fn prompt(app: &App) -> &Prompt {
    let Some(Modal::Prompt(prompt)) = &app.modal else {
        panic!("expected prompt")
    };
    prompt
}

fn user_config(app: &mut App, text: &str) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.star");
    fs::write(&path, text).unwrap();
    let options = Options {
        user_config: Some(path),
        keys: Some(crate::config::KeySet::Vim),
        ..Options::default()
    };
    let settings = Sources::new(options, dir.path())
        .unwrap()
        .load(&app.workspace, &CancellationToken::new())
        .unwrap();
    app.configure(settings, false);
}

#[test]
fn delay_and_popup_cover_every_prefix_with_contextual_hints() {
    let mut app = review_app();
    let now = Instant::now();
    for (prefix, mods, continuation) in [
        ('g', KeyModifiers::NONE, "g"),
        ('z', KeyModifiers::NONE, "a"),
        ('[', KeyModifiers::NONE, "c"),
        (']', KeyModifiers::NONE, "c"),
        ('w', KeyModifiers::CONTROL, "v"),
    ] {
        input(&mut app, KeyCode::Char(prefix), mods, now);
        assert!(app.chord_label().is_some(), "{prefix}");
        assert!(app.chord_hints().is_empty());
        assert_eq!(
            app.input_tick(now + Duration::from_millis(299)),
            Update::Unchanged
        );
        assert_eq!(
            app.input_tick(now + Duration::from_millis(300)),
            Update::Redraw
        );
        let hints = app.chord_hints();
        assert!(
            hints.iter().any(|(label, _, _)| *label == continuation),
            "{prefix}"
        );
        assert_eq!(
            hints.iter().any(|(label, _, _)| *label == "/"),
            prefix == 'g'
        );
        let screen = render(&mut app);
        assert!(screen.contains(app.chord_label().unwrap()));
        input(&mut app, KeyCode::Esc, KeyModifiers::NONE, now);
        assert!(app.chord_label().is_none());
    }
    input(&mut app, KeyCode::Char('z'), KeyModifiers::NONE, now);
    input(
        &mut app,
        KeyCode::Char('m'),
        KeyModifiers::NONE,
        now + Duration::from_millis(10),
    );
    assert!(app.chord_hints().is_empty());
    assert!(app.review.folded(app.review.cursor()));
}

#[test]
fn custom_multistroke_chords_and_short_command_use_distinct_deadlines() {
    let mut app = review_app();
    user_config(
        &mut app,
        r#"
settings = config(keymap=keymap(
    hint_delay_ms=75,
    chord_timeout_ms=200,
    bindings={"F2": "help", "F2 x y": "worktree 2", "F3": "base feature/one"},
))
"#,
    );
    let now = Instant::now();
    input(&mut app, KeyCode::F(2), KeyModifiers::NONE, now);
    assert_eq!(app.input_deadline(), Some(now + Duration::from_millis(75)));
    app.input_tick(now + Duration::from_millis(75));
    assert_eq!(app.chord_hints()[0].0, "x");
    assert_eq!(app.input_deadline(), Some(now + Duration::from_millis(200)));
    app.handle_at(
        Event::Key(KeyEvent::new_with_kind(
            KeyCode::F(2),
            KeyModifiers::NONE,
            KeyEventKind::Repeat,
        )),
        now,
    );
    assert!(app.chord_label().is_some());
    app.input_tick(now + Duration::from_millis(200));
    assert!(matches!(app.modal, Some(Modal::Help(_))));
    press(&mut app, 'q');
    input(&mut app, KeyCode::F(2), KeyModifiers::NONE, now);
    input(&mut app, KeyCode::Char('x'), KeyModifiers::NONE, now);
    app.input_tick(now + Duration::from_millis(75));
    assert_eq!(app.chord_hints()[0].1, "worktree 2");
    let from_key = input(&mut app, KeyCode::Char('y'), KeyModifiers::NONE, now);
    assert_eq!(from_key, named(&mut app, "worktree 2"));
    assert_eq!(from_key, Update::Repository(RepositoryRequest::Worktree(2)));
    assert_eq!(
        input(&mut app, KeyCode::F(3), KeyModifiers::NONE, now),
        named(&mut app, "base feature/one")
    );
}

#[test]
fn same_worktree_refresh_preserves_a_pending_chord() {
    let mut app = review_app();
    press(&mut app, 'z');
    assert_eq!(app.chord_label(), Some("z"));

    app.configure(app.settings.clone(), false);
    assert_eq!(app.chord_label(), Some("z"));
    let (_, generation) = app.scan(RepositoryRequest::Refresh).unwrap();
    assert_eq!(app.chord_label(), Some("z"));
    let mut view = review_app().repository.unwrap();
    view.review = Review::build(&view.comparison, generation, &CancellationToken::new())
        .unwrap()
        .into();
    app.scanned(Ok(Some(view)));
    assert_eq!(app.chord_label(), Some("z"));
    press(&mut app, 'm');
    assert!(app.review.folded(app.review.cursor()));

    press(&mut app, 'z');
    let mut settings = app.settings.clone();
    settings.keymap.hint_delay_ms += 1;
    app.configure(settings, false);
    assert!(app.chord_label().is_none());

    press(&mut app, 'z');
    app.scan(RepositoryRequest::Worktree(2)).unwrap();
    assert!(app.chord_label().is_none());
}

#[test]
fn command_completion_keeps_cursor_suffix_quoting_unicode_and_fresh_context() {
    let mut app = review_app();
    let now = Instant::now();
    press(&mut app, ':');
    app.handle(Event::Paste("ba feature/one".into()));
    input(&mut app, KeyCode::Home, KeyModifiers::NONE, now);
    input(&mut app, KeyCode::Right, KeyModifiers::NONE, now);
    input(&mut app, KeyCode::Right, KeyModifiers::NONE, now);
    input(&mut app, KeyCode::Tab, KeyModifiers::NONE, now);
    assert_eq!(prompt(&app).text, "base feature/one");
    input(&mut app, KeyCode::Esc, KeyModifiers::NONE, now);
    assert!(matches!(app.modal, Some(Modal::Prompt(_))));
    assert!(prompt(&app).completion.is_none());
    input(&mut app, KeyCode::Esc, KeyModifiers::NONE, now);
    press(&mut app, ':');
    app.handle(Event::Paste("worktree \"/demo/o".into()));
    input(&mut app, KeyCode::Tab, KeyModifiers::NONE, now);
    assert_eq!(prompt(&app).text, "worktree \"/demo/other tree\"");
    assert_eq!(
        input(&mut app, KeyCode::Enter, KeyModifiers::NONE, now),
        Update::Repository(RepositoryRequest::Worktree(2))
    );

    press(&mut app, ':');
    app.handle(Event::Paste("help \"東x京\"".into()));
    for _ in 0..2 {
        input(&mut app, KeyCode::Left, KeyModifiers::NONE, now);
    }
    input(&mut app, KeyCode::Backspace, KeyModifiers::NONE, now);
    assert_eq!(prompt(&app).text, "help \"東京\"");
    input(&mut app, KeyCode::Esc, KeyModifiers::NONE, now);

    press(&mut app, ':');
    app.handle(Event::Paste("base feature/".into()));
    input(&mut app, KeyCode::Tab, KeyModifiers::NONE, now);
    assert!(prompt(&app).completion.is_some());
    app.scan(RepositoryRequest::Refresh).unwrap();
    assert!(prompt(&app).completion.is_none());
    input(&mut app, KeyCode::Tab, KeyModifiers::NONE, now);
    assert!(prompt(&app).completion.is_some());
    assert_eq!(prompt(&app).text, "base feature/one");
    app.scan(RepositoryRequest::Worktree(2)).unwrap();
    assert!(prompt(&app).completion.is_none());
    input(&mut app, KeyCode::Tab, KeyModifiers::NONE, now);
    assert!(prompt(&app).completion.is_none());
}

#[test]
fn pointer_dispatches_shared_actions_and_invalidates_old_geometry() {
    let mut app = review_app();
    render(&mut app);
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), 1, 3);
    assert!(app.review.folded(app.review.cursor()));
    named(&mut app, "review_toggle_fold");
    assert!(!app.review.folded(app.review.cursor()));

    render(&mut app);
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), 23, 4);
    mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), 16, 6);
    assert_eq!(app.mode, Mode::Visual);
    let cursor = app.review.cursor();
    let file = &app.repository.as_ref().unwrap().review.files[cursor.file];
    assert!(app.review.in_selection(cursor, file));
    let deletion = crate::review::Cursor {
        file: 0,
        row: crate::review::Row::Line(0, 1),
    };
    assert!(!app.review.in_selection(deletion, file));
    mouse(&mut app, MouseEventKind::Up(MouseButton::Left), 16, 6);
    named(&mut app, "mouse_toggle");
    // Toggling capture does not mutate the source selection.
    assert_eq!(app.mode, Mode::Visual);
    named(&mut app, "mouse_toggle");
    input(&mut app, KeyCode::Esc, KeyModifiers::NONE, Instant::now());

    press(&mut app, ' ');
    press(&mut app, 'e');
    assert_eq!(app.focus, Pane::Sidebar);
    render(&mut app);
    let old = app.review.cursor();
    let before = app.review.rows(app.review_height()).next().unwrap().0;
    mouse(&mut app, MouseEventKind::ScrollDown, 54, 6);
    assert_eq!(app.focus, Pane::Sidebar);
    assert_ne!(
        before,
        app.review.rows(app.review_height()).next().unwrap().0
    );
    assert_eq!(old, app.review.cursor());

    render(&mut app);
    let sidebar = app.layout().sidebar.width;
    mouse(
        &mut app,
        MouseEventKind::Down(MouseButton::Left),
        sidebar - 1,
        6,
    );
    mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), 99, 6);
    assert_eq!(app.layout().sidebar.width, app.width / 2);
    render(&mut app);
    app.handle(Event::Resize(40, 10));
    assert_eq!(
        mouse(&mut app, MouseEventKind::Down(MouseButton::Left), 30, 5),
        Update::Unchanged
    );
    assert_eq!(app.focus, Pane::Sidebar);
}

#[test]
fn named_and_pointer_worktree_actions_use_the_same_availability() {
    let mut app = review_app();
    assert_eq!(named(&mut app, "worktree 3"), Update::Redraw);
    assert!(app.modal.is_none());
    assert_eq!(
        app.key_notice.as_deref(),
        Some(":worktree: Not possible here.")
    );
    named(&mut app, "worktrees");
    assert_eq!(
        click_dialog_row(&mut app, "folder missing"),
        Update::Unchanged
    );
    let action = click_dialog_row(&mut app, "other tree");
    assert_eq!(action, Update::Repository(RepositoryRequest::Worktree(2)));
}

#[test]
fn workspace_tree_groups_toggle_through_pointer_actions_at_compact_width() {
    let mut app = review_app();
    named(&mut app, "layout");
    assert!(render(&mut app).contains("* demo"));
    click_dialog_row(&mut app, "− demo");
    assert!(!render(&mut app).contains("* demo"));
    app.handle(Event::Resize(46, 14));
    click_dialog_row(&mut app, "+ demo");
    assert!(render(&mut app).contains("* demo"));
}

#[test]
fn needs_you_puts_the_urgent_worktrees_first_and_opens_them_by_mouse() {
    use super::needs::{Need, Worktree};
    use crate::store::{Activity, ObservedActivity, WorkspaceInbox, WorktreeOverview};

    let mut app = review_app();
    let here = app
        .repository
        .as_ref()
        .unwrap()
        .comparison
        .workspace
        .clone();
    let entry = |root: &str, unread, failed, activity: Option<(Activity, bool)>| {
        let mut workspace = here.clone();
        workspace.root = PathBuf::from(root);
        Worktree {
            workspace,
            overview: WorktreeOverview {
                inbox: WorkspaceInbox {
                    unread,
                    failed,
                    binding: activity.is_some().then_some(1),
                    activity: activity.map(|(state, stale)| ObservedActivity {
                        state,
                        observed_at: 0,
                        expires_at: 0,
                        stale,
                        detail: None,
                    }),
                    ..WorkspaceInbox::default()
                },
                ..WorktreeOverview::default()
            },
            unreadable: false,
        }
    };
    app.live_status.worktrees = vec![
        entry("/demo", 0, 0, None),
        entry("/works", 0, 0, Some((Activity::Working, false))),
        entry("/quiet", 0, 0, Some((Activity::NeedsAttention, true))),
        entry("/asks", 0, 0, Some((Activity::NeedsAttention, false))),
        entry("/demo/other tree", 1, 0, Some((Activity::Working, false))),
        entry("/failed", 1, 1, Some((Activity::Idle, false))),
    ];
    let needs: Vec<_> = app.needs_rows().iter().map(|entry| entry.need()).collect();
    assert_eq!(
        needs,
        [
            Need::Failed,
            Need::Replied,
            Need::Asks,
            Need::Working,
            Need::Unknown,
            Need::NoAgent,
        ]
    );
    assert!(render(&mut app).contains("[Needs you 3]"));
    press(&mut app, ' ');
    press(&mut app, 'n');
    assert_eq!(
        click_dialog_row(&mut app, "other tree"),
        Update::Repository(RepositoryRequest::Worktree(2)),
    );
    // It could not be opened, so a later visit starts normally.
    app.scanned(Err(std::io::Error::other("gone")));
    assert_eq!(app.needs_next, None);

    // At a file that waits for review nothing moves.
    let before = app.review.cursor();
    named(&mut app, "needs_you");
    click_dialog_row(&mut app, "demo (here)");
    assert!(app.modal.is_none());
    assert_eq!(app.review.cursor(), before);
}

#[test]
fn worktree_search_keeps_the_original_number_for_pointer_actions() {
    let mut app = review_app();
    app.repository.as_mut().unwrap().worktrees[1].branch = Some("refs/heads/another-topic".into());
    named(&mut app, "worktrees");
    for key in "/anthtopic".chars() {
        press(&mut app, key);
    }
    assert_eq!(app.selected_worktree_number(), Some(2));
    assert_eq!(
        click_dialog_row(&mut app, "another-topic"),
        Update::Repository(RepositoryRequest::Worktree(2)),
    );
}

#[test]
fn agent_worktree_picker_reuses_named_and_pointer_actions() {
    let mut app = review_app();
    render(&mut app);
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), 95, 0);
    assert!(matches!(
        app.modal,
        Some(Modal::Launch(super::launch::Dialog::DiscoverSelect {
            worktree: None,
            ..
        }))
    ));
    input(
        &mut app,
        KeyCode::Char('w'),
        KeyModifiers::CONTROL,
        Instant::now(),
    );
    assert_eq!(app.selected_worktree_number(), Some(1));
    press(&mut app, 'j');
    click_text(&mut app, "[u Connect agent]");
    assert!(matches!(
        app.modal,
        Some(Modal::Launch(super::launch::Dialog::DiscoverSelect { worktree: Some(ref root), .. }))
            if root == Path::new("/demo/other tree")
    ));
}

#[test]
fn rows_and_letters_of_a_popup_work_from_the_keyboard() {
    let mut app = review_app();
    named(&mut app, "agent_status");
    assert!(render(&mut app).contains("› Start an agent…"));
    press(&mut app, 'j');
    assert!(render(&mut app).contains("› Use a running agent…"));
    input(&mut app, KeyCode::Up, KeyModifiers::NONE, Instant::now());
    assert!(render(&mut app).contains("› Start an agent…"));
    input(&mut app, KeyCode::Enter, KeyModifiers::NONE, Instant::now());
    assert!(matches!(app.modal, Some(Modal::Launch(_))));
    input(&mut app, KeyCode::Esc, KeyModifiers::NONE, Instant::now());
    named(&mut app, "worktrees");
    press(&mut app, 'j');
    assert!(render(&mut app).contains("/demo/other tree"));
    // In the field the letters are text. In the list they act.
    input(&mut app, KeyCode::Tab, KeyModifiers::NONE, Instant::now());
    press(&mut app, 'i');
    assert!(render(&mut app).contains("Filter: i"));
    input(
        &mut app,
        KeyCode::Backspace,
        KeyModifiers::NONE,
        Instant::now(),
    );
    input(&mut app, KeyCode::Tab, KeyModifiers::NONE, Instant::now());
    app.handle(Event::Resize(40, 12));
    assert!(render(&mut app).contains("[i New from an issue]"));
    press(&mut app, 'i');
    assert!(matches!(app.modal, Some(Modal::Tracker(_))));
}

#[test]
fn the_start_form_changes_the_model_and_reads_the_command_by_mouse() {
    let mut app = review_app();
    user_config(
        &mut app,
        r#"
settings = config(
    agent_defaults = {"adapter": "local", "agent": "console", "model": "preferred"},
    mouse_capture = True,
    adapters = [adapter(id = "local", module = "launcher.star", review_delivery = False,
        agents = {"console": {"provider": "fixture", "models": ["second", "preferred"]}},
        lifecycle = {"launch": "launch"},
    )],
)
"#,
    );
    named(&mut app, "new_agent");
    let rendered = render(&mut app);
    assert!(rendered.contains("Agent     console"));
    assert!(rendered.contains("Model     ‹ preferred ›"));
    assert_eq!(click_dialog_row(&mut app, "Model"), Update::Redraw);
    assert!(render(&mut app).contains("› Model     ‹ second ›"));
    // Letters go to the task from every row.
    for ch in "fix".chars() {
        press(&mut app, ch);
    }
    assert!(render(&mut app).contains("fix"));
    let Update::Launch(request) = click_dialog_row(&mut app, "Exact command") else {
        panic!("the exact command is read from the launcher");
    };
    let super::launch::Request::Preview {
        workspace,
        selection,
        ..
    } = *request
    else {
        panic!("reading the command must not start anything");
    };
    assert_eq!(workspace.root, Path::new("/demo"));
    assert_eq!(selection.model.as_deref(), Some("second"));
}

#[test]
fn worktree_picker_dispatches_new_checkout_and_send_task_from_mouse() {
    let mut app = review_app();
    let worktrees = &mut app.repository.as_mut().unwrap().worktrees;
    let more = worktrees[0].clone();
    worktrees.extend((0..20).map(|index| WorkspaceLocation {
        root: format!("/demo/checkout-{index}").into(),
        ..more.clone()
    }));
    named(&mut app, "worktrees");
    click_text(&mut app, "[i New from an issue]");
    assert!(matches!(app.modal, Some(Modal::Tracker(_))));
    input(&mut app, KeyCode::Esc, KeyModifiers::NONE, Instant::now());
    named(&mut app, "worktrees");
    click_text(&mut app, "[t New with a task]");
    assert!(matches!(app.modal, Some(Modal::WorktreeTask(
        super::worktree_tasks::Dialog::Draft(ref form)
    )) if form.with_task));
    input(&mut app, KeyCode::Esc, KeyModifiers::NONE, Instant::now());
    named(&mut app, "worktrees");
    press(&mut app, 'j');
    let update = click_text(&mut app, "[s Send a task]");
    assert_eq!(update, Update::Repository(RepositoryRequest::Worktree(2)));
    assert_eq!(
        app.pending_task.as_ref().unwrap().root,
        Path::new("/demo/other tree")
    );
}

#[test]
fn dashboard_layers_widget_task_data_and_keeps_focus_on_refresh() {
    let area = tempfile::tempdir().unwrap();
    let workspace = area.path().canonicalize().unwrap().join("project");
    let project = workspace.join(".remeow");
    std::fs::create_dir_all(&project).unwrap();
    let user = area.path().join("user.star");
    std::fs::write(
        &user,
        r#"settings = config(start_page = {
        "profile": "triage",
        "profiles": {"triage": [
            {"widget": "tasks", "rows": 2},
            {"widget": "invalid"},
            {"widget": "worktrees"},
            {"widget": "sessions", "visible": False},
        ]},
    })"#,
    )
    .unwrap();
    std::fs::write(project.join("config.star"), r#"settings = config(start_page_widgets = [
        start_page_widget(id = "tasks", title = "Tracker tasks", module = "tasks.star", inputs = ["task", "worktrees"]),
        start_page_widget(id = "invalid", title = "Broken widget", module = "invalid.star"),
    ])"#).unwrap();
    std::fs::write(
        project.join("tasks.star"),
        r#"api_version = 1
def render(data, context):
    target = data["worktrees"][1]
    return [
        {"kind": "row", "id": "task", "label": data["task"]["title"], "command": "worktree 2"},
        {"kind": "counter", "id": "count", "label": target["name"], "value": 2},
        {"kind": "text", "id": "extra", "text": "HIDDEN_BY_ROW_LIMIT"},
    ]
"#,
    )
    .unwrap();
    std::fs::write(
        project.join("invalid.star"),
        r#"api_version = 1
def render(data, context):
    return [{"kind": "row", "id": "broken", "label": "Broken", "command": "unknown_command"}]
"#,
    )
    .unwrap();
    let sources = crate::config::Sources::new(
        crate::config::Options {
            user_config: Some(user),
            trust_workspace_config: true,
            ..Default::default()
        },
        &workspace,
    )
    .unwrap();
    let cancel = CancellationToken::new();
    let mut app = review_app();
    app.configure(sources.load(&workspace, &cancel).unwrap(), false);
    app.repository.as_mut().unwrap().linked_task = Some(crate::tracker::LinkedTask {
        task: crate::tracker::Task {
            key: crate::tracker::Key {
                provider: "fixture".into(),
                project: "owner/repo".into(),
                issue: "14".into(),
            },
            title: "CHECK_BEFORE_MERGE".into(),
            url: "https://example.invalid/issue/14".into(),
            description: String::new(),
            status: "OPEN".into(),
            shortened: false,
        },
        fetched_at: 1,
    });
    let evaluate = |app: &mut App, request| {
        let ticket = crate::domain::Ticket {
            workspace: app.repository_version,
            request,
        };
        app.dashboard.ticket = Some(ticket);
        let result = app
            .dashboard_job()
            .unwrap()
            .run(&cancel)
            .map_err(std::io::Error::other);
        app.dashboard_finished(ticket, result);
    };
    assert_eq!(named(&mut app, "start_page"), Update::DashboardRefresh);
    evaluate(&mut app, 1);
    let screen = render(&mut app);
    assert!(screen.contains("Tracker tasks"));
    assert!(screen.contains("CHECK_BEFORE_MERGE"));
    assert!(screen.contains("invalid command") || screen.contains("unknown command"));
    assert!(screen.contains("Worktrees"));
    assert!(!screen.contains("HIDDEN_BY_ROW_LIMIT"));
    assert!(!screen.contains("Saved layouts"));

    std::fs::write(
        project.join("tasks.star"),
        r#"api_version = 1
def render(data, context):
    return [
        {"kind": "text", "id": "first", "text": "READY"},
        {"kind": "row", "id": "task", "label": data["task"]["title"], "command": "worktree 2"},
    ]
"#,
    )
    .unwrap();
    assert_eq!(
        named(&mut app, "start_page_refresh tasks"),
        Update::DashboardRefresh
    );
    evaluate(&mut app, 2);
    assert_eq!(app.dashboard.selected, 1);
    assert!(render(&mut app).contains("Worktrees"));
    app.handle(Event::Resize(46, 14));
    assert_eq!(
        input(&mut app, KeyCode::Enter, KeyModifiers::NONE, Instant::now()),
        Update::Repository(RepositoryRequest::Worktree(2)),
    );

    named(&mut app, "start_page");
    evaluate(&mut app, 3);
    assert_eq!(
        click_dialog_row(&mut app, "CHECK_BEFORE_MERGE"),
        Update::Repository(RepositoryRequest::Worktree(2)),
    );
}

#[test]
fn checkpoint_picker_selects_the_requested_comparison_and_bounds_manual_names() {
    use crate::app::repository::{CheckpointChoice, CheckpointView};

    let mut app = review_app();
    assert_eq!(
        app.comparison_options()
            .iter()
            .take(2)
            .map(|option| (
                option.label.as_str(),
                option.current,
                option.action.is_some()
            ))
            .collect::<Vec<_>>(),
        [
            ("Last commit", true, true),
            ("My last review", false, false)
        ]
    );
    let view = app.repository.as_mut().unwrap();
    view.checkpoints = vec![
        CheckpointChoice {
            id: 8,
            label: "Latest manual".into(),
        },
        CheckpointChoice {
            id: 5,
            label: "Published review".into(),
        },
    ];
    view.previous_handoff = Some(5);
    assert_eq!(
        named(&mut app, "compare"),
        Update::Repository(RepositoryRequest::Checkpoint(5))
    );
    assert_eq!(named(&mut app, "use_checkpoint 99"), Update::Redraw);
    assert!(
        app.checkpoint_notice
            .as_deref()
            .unwrap()
            .contains("retained snapshot")
    );
    assert_eq!(named(&mut app, "compare_against"), Update::Redraw);
    assert_eq!(press(&mut app, 'j'), Update::Redraw);
    assert_eq!(press(&mut app, 'j'), Update::Redraw);
    assert_eq!(
        input(&mut app, KeyCode::Enter, KeyModifiers::NONE, Instant::now()),
        Update::Repository(RepositoryRequest::Checkpoint(8))
    );
    app.repository.as_mut().unwrap().checkpoint = Some(CheckpointView {
        id: 8,
        metadata: None,
        coverage: Default::default(),
        unavailable: 0,
    });
    assert_eq!(
        named(&mut app, "compare"),
        Update::Repository(RepositoryRequest::Git)
    );

    assert_eq!(named(&mut app, "checkpoint"), Update::Redraw);
    app.handle(Event::Paste("x".repeat(126) + "\n💡"));
    assert_eq!(press(&mut app, 'a'), Update::Redraw);
    assert_eq!(press(&mut app, 'b'), Update::Redraw);
    assert_eq!(press(&mut app, 'c'), Update::Redraw);
    let Some(Modal::CheckpointName(name)) = &app.modal else {
        panic!("checkpoint name editor expected");
    };
    assert_eq!(name, &("x".repeat(126) + "ab"));
    input(
        &mut app,
        KeyCode::Backspace,
        KeyModifiers::NONE,
        Instant::now(),
    );
    assert!(matches!(
        input(&mut app, KeyCode::Enter, KeyModifiers::NONE, Instant::now()),
        Update::Checkpoint(_)
    ));
    let ticket = crate::domain::Ticket {
        workspace: app.repository_version,
        request: 1,
    };
    app.checkpoint_ticket = Some(ticket);
    assert!(!app.command_available(crate::config::Command::CreateCheckpoint));
    assert!(!app.finish_checkpoint(ticket, Err(std::io::Error::other("capture failed"))));
    assert_eq!(app.checkpoint_notice.as_deref(), Some("capture failed"));
    assert!(app.command_available(crate::config::Command::CreateCheckpoint));
    assert!(app.finish_checkpoint(ticket, Ok(9)));
    assert_eq!(
        app.checkpoint_notice.as_deref(),
        Some("Captured checkpoint #9")
    );
}

#[test]
fn conversation_navigation_preserves_selection_and_unread_position() {
    use crate::{
        app::conversations::{self, Reading, Status, View},
        store::{
            Conversation, ConversationLine, ConversationPreview, Message, Thread, ThreadState,
        },
    };

    let mut app = review_app();
    let thread = |id| Thread {
        id,
        session: Some("default".into()),
        directive_id: None,
        state: ThreadState::Open,
        original_anchor: None,
        confirmed_anchor: None,
    };
    let entry = |id| ConversationPreview {
        thread: thread(id),
        unread: 1,
        first: None,
        last: None,
        reply: None,
    };
    let list = |ids: &[i64]| Reading {
        review: None,
        status: Status::default(),
        list: Some(ids.iter().map(|id| entry(*id)).collect()),
        room: None,
        projected: None,
        thread_generation: None,
        candidates: None,
        error: None,
    };
    assert_eq!(named(&mut app, "thread invalid"), Update::Redraw);
    assert!(
        app.chat
            .notice
            .as_deref()
            .unwrap()
            .contains("positive thread ID")
    );
    assert_eq!(named(&mut app, "threads"), Update::ConversationRefresh);
    assert!(app.conversation_read(Ok(list(&[3, 5]))));
    assert_eq!(press(&mut app, 'j'), Update::Redraw);
    assert!(app.conversation_read(Ok(list(&[5, 3]))));
    assert_eq!(
        input(&mut app, KeyCode::Enter, KeyModifiers::NONE, Instant::now()),
        Update::ConversationRefresh
    );
    assert_eq!(
        app.conversation_poll().unwrap().1,
        View::Thread { id: 5, seen: None }
    );

    assert!(app.conversation_read(Ok(Reading {
        review: None,
        status: Status::default(),
        list: None,
        room: Some(Conversation {
            thread: thread(5),
            lines: vec![ConversationLine {
                message: Message {
                    id: 12,
                    thread_id: 5,
                    session: "default".into(),
                    agent_binding_id: Some(1),
                    reply_to: None,
                    delivery_id: None,
                    body: "A new agent message".into(),
                },
                receipt: None,
                unstructured: false,
                artifacts: Vec::new(),
            }],
        }),
        projected: None,
        thread_generation: None,
        candidates: None,
        error: None,
    })));
    assert_eq!(
        app.conversation_poll().unwrap().1,
        View::Thread {
            id: 5,
            seen: Some(12)
        }
    );
    assert_eq!(press(&mut app, 'k'), Update::Redraw);
    assert_eq!(
        app.conversation_poll().unwrap().1,
        View::Thread { id: 5, seen: None }
    );
    assert_eq!(press(&mut app, 'j'), Update::Redraw);
    assert_eq!(
        app.conversation_poll().unwrap().1,
        View::Thread {
            id: 5,
            seen: Some(12)
        }
    );
    assert!(app.conversation_read(Err(std::io::Error::other("store unavailable"))));
    assert_eq!(app.chat.notice.as_deref(), Some("store unavailable"));
    assert_eq!(press(&mut app, 'c'), Update::Redraw);
    app.handle(Event::Paste("reply\0\n".into()));
    assert_eq!(press(&mut app, 'x'), Update::Redraw);
    let Some(Modal::Conversation(conversations::Dialog::Thread { draft, .. })) = &app.modal else {
        panic!("conversation editor expected");
    };
    assert_eq!(draft.as_deref(), Some("reply\nx"));
    input(&mut app, KeyCode::Esc, KeyModifiers::NONE, Instant::now());
    // Without a place for drafts the reply stays open. An empty one closes.
    let Some(Modal::Conversation(conversations::Dialog::Thread { draft, .. })) = &app.modal else {
        panic!("the reply stays open");
    };
    assert_eq!(draft.as_deref(), Some("reply\nx"));
    input(
        &mut app,
        KeyCode::Char('u'),
        KeyModifiers::CONTROL,
        Instant::now(),
    );
    input(&mut app, KeyCode::Esc, KeyModifiers::NONE, Instant::now());
    let Some(Modal::Conversation(conversations::Dialog::Thread { draft, .. })) = &app.modal else {
        panic!("conversation remains open after cancelling a draft");
    };
    assert!(draft.is_none());
}

#[test]
fn source_thread_markers_are_side_specific_and_traversal_reveals_folded_source() {
    use super::directives::ProjectedThread;
    use crate::{
        packet::{LineRange, Location, RepoPath, Side as PacketSide},
        review::{Cursor, Row, Side},
        store::{ConversationPreview, Thread, ThreadState},
    };

    let mut app = review_app();
    let review = Arc::clone(&app.repository.as_ref().unwrap().review);
    let marker = |id, file: usize, side: Side, state, unread| {
        let source = &review.files[file];
        let identity = source.source_identity(side).unwrap();
        let location = Location {
            path: RepoPath::from_relative(&source.path).unwrap(),
            range: Some(LineRange { start: 2, end: 2 }),
            side: if side == Side::Current {
                PacketSide::Current
            } else {
                PacketSide::Baseline
            },
            source_generation: format!("fixture:{identity}"),
            symbol: None,
            excerpt: None,
            provenance: None,
        };
        ProjectedThread {
            preview: ConversationPreview {
                thread: Thread {
                    id,
                    session: Some("default".into()),
                    directive_id: None,
                    state,
                    original_anchor: None,
                    confirmed_anchor: None,
                },
                unread,
                first: None,
                last: None,
                reply: None,
            },
            attached: Some(location),
            rewritten: false,
            path: Some(source.path.clone()),
            identity: Some(identity),
        }
    };
    app.chat.source_threads = vec![
        marker(2, 0, Side::Base, ThreadState::Resolved, 0),
        marker(3, 0, Side::Current, ThreadState::Open, 0),
        marker(4, 0, Side::Current, ThreadState::Open, 1),
        marker(5, 1, Side::Current, ThreadState::Open, 1),
    ];
    let file = &review.files[0];
    assert_eq!(
        app.thread_marker(&file.path, Side::Base, 1, file.source_identity(Side::Base)),
        Some('✓')
    );
    assert_eq!(
        app.thread_marker(
            &file.path,
            Side::Current,
            1,
            file.source_identity(Side::Current)
        ),
        Some('●')
    );
    assert_eq!(
        app.thread_marker(
            &file.path,
            Side::Current,
            0,
            file.source_identity(Side::Current)
        ),
        None
    );
    assert_eq!(
        app.thread_marker(
            &file.path,
            Side::Current,
            1,
            file.source_identity(Side::Base)
        ),
        None
    );
    let cursor = Cursor {
        file: 0,
        row: Row::File,
    };
    app.review.reveal(&review, cursor, Side::Current, 12);
    named(&mut app, "review_toggle_fold");
    assert!(app.review.folded(cursor));
    assert_eq!(named(&mut app, "thread_source 3"), Update::Redraw);
    assert!(!app.review.folded(cursor));
    assert_eq!(app.source_position().as_deref(), Some("2:1"));
    assert_eq!(
        named(&mut app, "source_threads"),
        Update::ConversationRefresh
    );
    let Some(Modal::Conversation(conversations::Dialog::List {
        entries: Some(entries),
        ..
    })) = &app.modal
    else {
        panic!("expected overlapping threads")
    };
    assert_eq!(
        entries
            .iter()
            .map(|row| match row {
                conversations::Row::Thread(entry) => entry.thread.id,
                conversations::Row::Draft { .. } => 0,
            })
            .collect::<Vec<_>>(),
        // The unread one comes first.
        vec![4, 3]
    );
    press(&mut app, 'q');
    assert_eq!(named(&mut app, "thread_next"), Update::Redraw);
    assert_eq!(app.review.cursor().file, 0);
    assert_eq!(named(&mut app, "thread_next"), Update::Redraw);
    assert_eq!(app.review.cursor().file, 1);
    assert_eq!(named(&mut app, "thread_previous"), Update::Redraw);
    assert_eq!(app.review.cursor().file, 0);
    assert_eq!(named(&mut app, "thread_unread_next"), Update::Redraw);
    assert_eq!(app.review.cursor().file, 1);
    assert_eq!(named(&mut app, "thread_unread_previous"), Update::Redraw);
    assert_eq!(app.review.cursor().file, 0);
    assert!(
        matches!(named(&mut app, "thread_done 3"), Update::Conversation(request) if matches!(*request, conversations::Request::Resolution { id: 3, resolve: true, .. }))
    );
    assert!(
        matches!(named(&mut app, "thread_done 2"), Update::Conversation(request) if matches!(*request, conversations::Request::Resolution { id: 2, resolve: false, .. }))
    );
    assert_eq!(named(&mut app, "thread_done 99"), Update::Redraw);
    assert_eq!(named(&mut app, "thread_source 99"), Update::Redraw);
    assert_eq!(
        named(&mut app, "thread_place 4"),
        Update::ConversationRefresh
    );
    assert!(app.chat.anchor_details);
    press(&mut app, 'j');
    press(&mut app, 'k');
    input(&mut app, KeyCode::Esc, KeyModifiers::NONE, Instant::now());
    assert!(!app.chat.anchor_details);
    press(&mut app, 'q');
    let mut unbound = marker(6, 2, Side::Current, ThreadState::Open, 0);
    unbound.attached = None;
    app.chat.source_threads.push(unbound);
    assert_eq!(named(&mut app, "thread_source 6"), Update::Redraw);
    assert_eq!(
        app.chat.notice.as_deref(),
        Some("The code of this thread changed. Choose its new place first.")
    );
    assert_eq!(named(&mut app, "threads"), Update::ConversationRefresh);
    for (filter, count) in [("Needs you", 2), ("Open", 4), ("Done", 1), ("All", 5)] {
        assert_eq!(
            input(&mut app, KeyCode::Tab, KeyModifiers::NONE, Instant::now()),
            Update::ConversationRefresh
        );
        assert_eq!(app.chat.filter.label(), filter);
        let Some(Modal::Conversation(conversations::Dialog::List {
            entries: Some(entries),
            ..
        })) = &app.modal
        else {
            panic!("expected filtered thread list")
        };
        assert_eq!(entries.len(), count);
    }
    press(&mut app, 'q');
    app.chat.source_threads.clear();
    assert_eq!(named(&mut app, "thread_next"), Update::Redraw);
    assert_eq!(
        app.chat.notice.as_deref(),
        Some("No attached threads match")
    );
}

#[test]
fn ambiguous_source_thread_stays_near_its_line_and_offers_candidates() {
    use super::{
        conversations::{Reading, Status},
        directives::{project_threads, thread_candidates},
    };
    use crate::{
        packet::{LineRange, Location, RepoPath, Side},
        store::{ConversationPreview, Thread, ThreadAnchor, ThreadState},
    };
    let mut app = review_app();
    let comparison = Arc::make_mut(&mut app.repository.as_mut().unwrap().comparison);
    comparison.changes[0].working.as_mut().unwrap().content =
        Content::Text(Arc::from(b"shared\nshared\n".as_slice()));
    let anchor = ThreadAnchor {
        location: Location {
            path: RepoPath::from_relative(&comparison.changes[0].path).unwrap(),
            range: Some(LineRange { start: 5, end: 5 }),
            side: Side::Current,
            source_generation: "fixture:old".into(),
            symbol: None,
            excerpt: Some("shared\n".into()),
            provenance: None,
        },
        evidence: None,
    };
    let preview = ConversationPreview {
        thread: Thread {
            id: 8,
            session: Some("default".into()),
            directive_id: None,
            state: ThreadState::Open,
            original_anchor: Some(anchor.clone()),
            confirmed_anchor: Some(anchor),
        },
        unread: 1,
        first: None,
        last: None,
        reply: None,
    };
    let cancellation = CancellationToken::new();
    let projected = project_threads(
        comparison,
        std::slice::from_ref(&preview),
        &[],
        &cancellation,
    );
    // The nearest of both lines is only a guess, and the choice stays open.
    let place = projected[0].attached.as_ref().unwrap();
    assert_eq!(place.range, Some(LineRange { start: 2, end: 2 }));
    assert!(projected[0].rewritten);
    let candidates = thread_candidates(comparison, &preview.thread, &cancellation);
    assert_eq!(candidates.len(), 2);
    app.chat.source_threads = projected;
    assert_eq!(
        named(&mut app, "thread_place 8"),
        Update::ConversationRefresh
    );
    let generation = app.repository.as_ref().unwrap().review.generation;
    assert!(app.conversation_read(Ok(Reading {
        review: None,
        status: Status::default(),
        list: None,
        room: None,
        projected: None,
        thread_generation: Some(generation),
        candidates: Some((8, candidates)),
        error: None
    })));
    press(&mut app, 'j');
    assert_eq!(app.chat.candidate, 1);
    press(&mut app, 'k');
    assert_eq!(app.chat.candidate, 0);
    press(&mut app, 'j');
    assert!(matches!(
        input(&mut app, KeyCode::Enter, KeyModifiers::NONE, Instant::now()),
        Update::Explore(_)
    ));
    assert!(app.modal.is_none());
}

#[test]
fn picker_retains_result_identity_across_batches_and_rejects_old_queries() {
    use super::search::{Batch, Hit, Location, Status, Work};
    let mut app = review_app();
    let hit = |name: &str| Hit {
        location: Location::Live {
            path: name.into(),
            line: None,
            byte: 0,
            identity: None,
        },
        snippet: String::new(),
    };
    assert_eq!(named(&mut app, "find_files"), Update::Search(Work::Query));
    let old = app.search.picker.as_ref().unwrap().id;
    assert_eq!(
        app.picker_batch(Batch::Hits(old, vec![hit("first.rs"), hit("second.rs")])),
        Update::Search(Work::Preview)
    );
    input(&mut app, KeyCode::Down, KeyModifiers::NONE, Instant::now());
    input(
        &mut app,
        KeyCode::Char('x'),
        KeyModifiers::CONTROL,
        Instant::now(),
    );
    assert!(
        app.search
            .picker
            .as_ref()
            .unwrap()
            .is_marked(&hit("second.rs"))
    );
    assert_eq!(press(&mut app, 's'), Update::Search(Work::Query));
    let current = app.search.picker.as_ref().unwrap().id;
    assert_ne!(old, current);
    assert_eq!(
        app.picker_batch(Batch::Hits(old, vec![hit("stale.rs")])),
        Update::Unchanged
    );
    assert_eq!(
        app.picker_batch(Batch::Hits(current, vec![hit("some.rs")])),
        Update::Search(Work::Preview)
    );
    assert_eq!(
        app.picker_batch(Batch::Hits(current, vec![hit("second.rs")])),
        Update::Search(Work::Preview)
    );
    let picker = app.search.picker.as_ref().unwrap();
    assert_eq!(picker.selected, 1);
    assert!(picker.is_marked(&picker.rows[1]));
    app.picker_batch(Batch::Done(
        current,
        Status::Ready {
            result_limit: false,
            scan_limit: false,
            skipped: 0,
        },
    ));
    let row = render_buffer(&mut app)
        .content()
        .chunks(usize::from(app.width))
        .position(|cells| {
            cells
                .iter()
                .map(|cell| cell.symbol())
                .collect::<String>()
                .contains("some.rs")
        })
        .unwrap();
    mouse(
        &mut app,
        MouseEventKind::Down(MouseButton::Left),
        10,
        row as u16,
    );
    assert_eq!(app.search.picker.as_ref().unwrap().selected, 0);
    input(
        &mut app,
        KeyCode::Char('q'),
        KeyModifiers::CONTROL,
        Instant::now(),
    );
    assert_eq!(app.search.quickfix.as_ref().unwrap().len(), 1);
    assert_eq!(
        app.search.quickfix.as_ref().unwrap()[0].location.path(),
        std::path::Path::new("second.rs")
    );
    assert_eq!(named(&mut app, "find_files"), Update::Search(Work::Query));
    input(&mut app, KeyCode::Up, KeyModifiers::ALT, Instant::now());
    assert_eq!(app.search.picker.as_ref().unwrap().query, "s");
}

#[test]
fn every_popup_shares_the_frame_and_keeps_the_cursor_inside() {
    for (width, height) in [(50, 16), (60, 18), (79, 24), (80, 24), (120, 36)] {
        for name in [
            "menu",
            "line_menu",
            "agent_status",
            "worktrees",
            "help",
            "themes",
            "find_files",
            "agent_setup",
            "threads",
            "messages",
            "comparison",
            "compare_against",
            "references",
            "checks",
            "protections",
        ] {
            let mut app = review_app();
            app.handle(Event::Resize(width, height));
            named(&mut app, name);
            assert!(
                !matches!(app.modal, None | Some(Modal::Prompt(_))),
                "{name} did not open a window"
            );
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal
                .draw(|frame| app.set_hit_map(crate::ui::draw_with_hits(frame, &app)))
                .unwrap();
            let buffer = terminal.backend().buffer().clone();
            let context = format!("{name} at {width}x{height}");
            let close = (0..width * height)
                .map(|index| (index % width, index / width))
                .find(|&(x, y)| {
                    x + 2 < width
                        && buffer[(x, y)].symbol() == "["
                        && buffer[(x + 1, y)].symbol() == "×"
                })
                .unwrap_or_else(|| panic!("no close control: {context}"));
            assert!(
                buffer
                    .content()
                    .iter()
                    .all(|cell| !cell.modifier.contains(ratatui::style::Modifier::SLOW_BLINK)),
                "{context}"
            );
            let cursor = terminal.get_cursor_position().unwrap();
            assert!(
                cursor.y >= close.1 && cursor.x < close.0 + 4,
                "{context}: {cursor:?}"
            );
            mouse(
                &mut app,
                MouseEventKind::Down(MouseButton::Left),
                close.0 + 1,
                close.1,
            );
            render(&mut app);
            if app.modal.is_some() {
                // The first Escape may only finish typing in the filter.
                mouse(
                    &mut app,
                    MouseEventKind::Down(MouseButton::Left),
                    close.0 + 1,
                    close.1,
                );
            }
            assert!(app.modal.is_none(), "{context}");
        }
    }
}

#[test]
fn a_screen_reader_gets_one_window_without_borders_at_a_time() {
    let rows = |app: &mut App| -> Vec<String> {
        let width = usize::from(app.width);
        render_buffer(app)
            .content()
            .chunks(width)
            .map(|cells| cells.iter().map(|cell| cell.symbol()).collect::<String>())
            .map(|row| row.trim_end().to_owned())
            .collect()
    };
    for name in [
        "menu",
        "line_menu",
        "agent_status",
        "worktrees",
        "help",
        "themes",
        "find_files",
        "agent_setup",
        "threads",
        "messages",
        "comparison",
        "compare_against",
        "references",
        "checks",
        "protections",
        "comment",
    ] {
        let mut app = review_app();
        app.settings.screen_reader = true;
        app.handle(Event::Resize(120, 36));
        if name == "comment" {
            press(&mut app, 'j');
            press(&mut app, 'j');
        }
        named(&mut app, name);
        assert!(app.modal.is_some(), "{name}");
        let rows = rows(&mut app);
        let screen = rows.join("\n");
        assert!(
            rows[0].starts_with(|ch: char| ch.is_alphabetic()),
            "{name}: {screen}"
        );
        let keys = rows.iter().rfind(|row| !row.is_empty()).unwrap();
        assert!(keys.contains("Esc"), "{name}: {screen}");
        assert!(!keys.starts_with(' '), "{name}: {screen}");
        assert!(
            !screen.contains(['│', '─', '╭', '╰', '┌', '└', '×']),
            "{name}: {screen}"
        );
        mouse(&mut app, MouseEventKind::Down(MouseButton::Left), 1, 35);
    }
    let mut app = review_app();
    app.settings.screen_reader = true;
    app.handle(Event::Resize(120, 36));
    app.sidebar = true;
    assert!(app.layout().sidebar.is_empty());
    app.focus = Pane::Sidebar;
    let layout = app.layout();
    assert_eq!(layout.sidebar, layout.body);
    input(&mut app, KeyCode::Esc, KeyModifiers::NONE, Instant::now());
    assert_eq!(app.focus, Pane::Main);
}

#[test]
fn a_line_and_a_selection_are_described_in_words() {
    let mut app = review_app();
    let describe = |app: &mut App| {
        named(app, "describe_line");
        app.message().unwrap().text
    };
    assert_eq!(
        describe(&mut app),
        "File code-00.rs, 1 change, not accepted."
    );
    let mut seen = Vec::new();
    for _ in 0..5 {
        press(&mut app, 'j');
        seen.push(describe(&mut app));
    }
    assert_eq!(
        seen,
        [
            "Change 1 of 1, not accepted.",
            "Unchanged, line 1.",
            "Removed, line 2.",
            "Added, line 2.",
            "Unchanged, line 3.",
        ]
    );
    app.settings.screen_reader = true;
    press(&mut app, 'V');
    assert_eq!(app.message().unwrap().text, "1 line selected");
    press(&mut app, 'k');
    assert_eq!(app.message().unwrap().text, "2 lines selected");
}

#[test]
fn clicking_outside_a_popup_closes_it_but_not_a_draft() {
    let mut app = review_app();
    named(&mut app, "agent_status");
    render(&mut app);
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), 50, 7);
    assert!(app.modal.is_some(), "a click on the frame content stays");
    app.modal = None;
    named(&mut app, "agent_status");
    app.handle(Event::Resize(100, 30));
    render(&mut app);
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), 0, 0);
    assert!(app.modal.is_none());
    press(&mut app, 'j');
    press(&mut app, 'j');
    named(&mut app, "comment");
    assert!(app.modal.is_some(), "{:?}", app.directives.notice);
    app.handle(Event::Paste("keep this text".into()));
    render(&mut app);
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), 0, 0);
    // This workspace has no place for drafts, so the text stays open.
    assert!(render(&mut app).contains("keep this text"));
    assert!(render(&mut app).contains("Cannot keep draft"));
    // Closing the question about a language server is not an answer.
    app.modal = Some(Modal::LanguagePreview { offset: 0 });
    render(&mut app);
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), 0, 0);
    assert!(app.modal.is_none());
    assert!(app.language.remember.is_none());
}

#[test]
fn typing_at_the_type_of_a_comment_goes_on_with_its_text() {
    let mut app = review_app();
    text_line(&mut app);
    named(&mut app, "comment");
    app.handle(Event::Paste("one".into()));
    let now = Instant::now();
    input(&mut app, KeyCode::Tab, KeyModifiers::NONE, now);
    assert!(render(&mut app).contains("[Tab Type]"));
    input(&mut app, KeyCode::Char('T'), KeyModifiers::SHIFT, now);
    press(&mut app, 'w');
    assert!(render(&mut app).contains("oneTw"));
}

#[test]
fn a_command_that_does_not_apply_closes_the_prompt_and_says_why() {
    let mut app = review_app();
    app.explore.mode = super::explore::MajorMode::Explore;
    named(&mut app, "review_gap_all");
    assert!(app.modal.is_none());
    assert_eq!(
        app.key_notice.as_deref(),
        Some(":review_gap_all: Only in the review.")
    );
    // A wrong command stays, so that it can be corrected.
    named(&mut app, "review_gap_al");
    assert!(prompt(&app).error.is_some());
}

#[test]
fn the_classic_set_names_only_its_own_keys() {
    let mut app = review_app();
    text_line(&mut app);
    app.use_keys(crate::config::KeySet::Classic);
    let now = Instant::now();
    assert!(!render(&mut app).contains("NORMAL"));
    input(&mut app, KeyCode::Down, KeyModifiers::SHIFT, now);
    let screen = render(&mut app);
    for text in ["[Ctrl-c Copy]", "[Esc Clear]", "SELECTING"] {
        assert!(screen.contains(text), "{text} missing in {screen}");
    }
    input(&mut app, KeyCode::Esc, KeyModifiers::NONE, now);
    input(&mut app, KeyCode::Char('y'), KeyModifiers::CONTROL, now);
    let notice = app.key_notice.clone().unwrap();
    assert!(notice.starts_with("Ctrl-y does nothing here."), "{notice}");
    input(&mut app, KeyCode::Char('p'), KeyModifiers::CONTROL, now);
    assert!(matches!(app.modal, Some(Modal::Picker)));
}

fn text_line(app: &mut App) {
    // The first changed line of the first file.
    for ch in "]cjj".chars() {
        press(app, ch);
    }
}

#[test]
fn leader_waits_like_in_vim_and_shows_its_keys_after_a_moment() {
    let mut app = review_app();
    let now = Instant::now();
    press(&mut app, ' ');
    assert!(app.modal.is_none() && app.chord_hints().is_empty());
    // A second Space jumps, before and after the hints are shown.
    press(&mut app, ' ');
    assert!(render(&mut app).contains("Flash"));
    input(&mut app, KeyCode::Esc, KeyModifiers::NONE, now);
    input(&mut app, KeyCode::Char(' '), KeyModifiers::NONE, now);
    app.input_tick(now + Duration::from_millis(300));
    let screen = render(&mut app);
    for text in ["Space  Jump", "q  Quit", "w  Finish review…"] {
        assert!(screen.contains(text), "{text}: {screen}");
    }
    press(&mut app, ' ');
    assert!(render(&mut app).contains("Flash"));
    input(&mut app, KeyCode::Esc, KeyModifiers::NONE, now);
    // A wrong key explains itself and does not comment or accept.
    for (ch, text) in [('c', "Space c is not assigned."), ('z', "Space z is not")] {
        press(&mut app, ' ');
        press(&mut app, ch);
        assert!(app.modal.is_none() && app.chord_label().is_none());
        assert!(render(&mut app).contains(text), "{text}");
    }
    // Space a only shows and hides, and Space A asks.
    press(&mut app, ' ');
    press(&mut app, 'a');
    assert!(app.review.shows_accepted());
    press(&mut app, ' ');
    press(&mut app, 'A');
    assert!(render(&mut app).contains("Accept all changes?"));
    input(&mut app, KeyCode::Esc, KeyModifiers::NONE, now);
    assert_eq!(app.review.progress().reviewed_hunks, 0);
}

#[test]
fn the_classic_menu_opens_at_once_and_runs_by_key_arrows_and_mouse() {
    let mut app = review_app();
    app.handle(Event::Resize(80, 24));
    app.settings.keymap = crate::config::Keymap::for_set(crate::config::KeySet::Classic);
    press(&mut app, ' ');
    let screen = render(&mut app);
    for text in ["Go to", "f Files…", "q Quit", "Enter open"] {
        assert!(screen.contains(text), "{text}");
    }
    press(&mut app, 'v');
    assert!(matches!(app.modal, Some(Modal::Worktrees(_))));
    input(&mut app, KeyCode::Esc, KeyModifiers::NONE, Instant::now());
    // The menu does not have to be drawn before the next key.
    press(&mut app, ' ');
    press(&mut app, 'g');
    assert!(matches!(app.modal, Some(Modal::AgentStatus { .. })));
    input(&mut app, KeyCode::Esc, KeyModifiers::NONE, Instant::now());
    press(&mut app, ' ');
    input(&mut app, KeyCode::Enter, KeyModifiers::NONE, Instant::now());
    assert!(matches!(app.modal, Some(Modal::Picker)));
    app.modal = None;
    press(&mut app, ' ');
    press(&mut app, '~');
    assert!(render(&mut app).contains("~ is not in this menu"));
    assert_eq!(press(&mut app, 'q'), Update::Quit);
}

#[test]
fn own_leader_keys_are_in_the_menu() {
    let mut app = review_app();
    app.handle(Event::Resize(100, 30));
    user_config(
        &mut app,
        r#"settings = config(keymap = keymap(bindings = {
            "<Leader> y": "mouse_toggle", "<Leader> z z": "reading_wrap",
            "<Leader> v": None,
        }))"#,
    );
    named(&mut app, "menu");
    let screen = render(&mut app);
    assert!(screen.contains("Your keys"));
    assert!(!screen.contains("Worktrees…"));
    let capture = app.settings.mouse.capture;
    press(&mut app, 'y');
    assert_ne!(app.settings.mouse.capture, capture);
    let wrap = app.settings.reading.wrap;
    for ch in [' ', 'z', 'z'] {
        press(&mut app, ch);
    }
    assert_ne!(app.settings.reading.wrap, wrap);
}

#[test]
fn enter_lists_actions_for_a_line_and_says_why_one_is_unavailable() {
    let mut app = review_app();
    text_line(&mut app);
    input(&mut app, KeyCode::Enter, KeyModifiers::NONE, Instant::now());
    let screen = render(&mut app);
    assert!(screen.contains("c Comment…"));
    assert!(screen.contains("a Accept change"));
    press(&mut app, 'a');
    assert!(app.modal.is_none());
    assert!(app.review.progress().reviewed_hunks > 0);
    let mut app = review_app();
    text_line(&mut app);
    press(&mut app, 'k');
    input(&mut app, KeyCode::Enter, KeyModifiers::NONE, Instant::now());
    if render(&mut app).contains("This line has not changed") {
        press(&mut app, 'a');
        assert!(app.modal.is_some(), "the menu stays and explains");
    }
    assert_eq!(app.review.progress().reviewed_hunks, 0);
}

#[test]
fn unknown_keys_and_the_first_interrupt_explain_themselves() {
    let mut app = review_app();
    let now = Instant::now();
    press(&mut app, 'Q');
    assert!(render(&mut app).contains("Q does nothing here."));
    press(&mut app, 'j');
    assert!(!render(&mut app).contains("does nothing here"));
    let interrupt = |app: &mut App, at| input(app, KeyCode::Char('c'), KeyModifiers::CONTROL, at);
    assert_eq!(interrupt(&mut app, now), Update::Redraw);
    assert!(render(&mut app).contains("Press Ctrl-c again to quit"));
    assert_eq!(
        interrupt(&mut app, now + Duration::from_secs(3)),
        Update::Redraw,
        "a late second press starts again"
    );
    assert_eq!(
        interrupt(&mut app, now + Duration::from_secs(4)),
        Update::Quit
    );
}

#[test]
fn vim_keys_and_arrows_share_one_selection() {
    let mut app = review_app();
    text_line(&mut app);
    app.use_keys(crate::config::KeySet::Vim);
    let now = Instant::now();
    input(&mut app, KeyCode::Right, KeyModifiers::SHIFT, now);
    assert!(app.exact_visual());
    press(&mut app, 'l');
    assert!(!app.exact_visual(), "a motion without Shift ends it");
    // After v every motion extends the selection until Esc.
    press(&mut app, 'v');
    press(&mut app, 'h');
    input(&mut app, KeyCode::Right, KeyModifiers::NONE, now);
    input(&mut app, KeyCode::Right, KeyModifiers::SHIFT, now);
    input(&mut app, KeyCode::Right, KeyModifiers::NONE, now);
    assert!(app.exact_visual());
    input(&mut app, KeyCode::Esc, KeyModifiers::NONE, now);
    assert!(!app.exact_visual());
}

#[test]
fn classic_keys_select_with_shift_and_copy_with_ctrl_c() {
    let mut app = review_app();
    text_line(&mut app);
    app.use_keys(crate::config::KeySet::Classic);
    let now = Instant::now();
    let row = app.review.cursor();
    press(&mut app, 'j');
    assert_eq!(app.review.cursor(), row, "letters do not move");
    assert!(app.key_notice.is_some());
    input(&mut app, KeyCode::Right, KeyModifiers::SHIFT, now);
    assert!(app.exact_visual());
    let Update::Yank(text) = input(&mut app, KeyCode::Char('c'), KeyModifiers::CONTROL, now) else {
        panic!("Ctrl-c copies the selection");
    };
    assert!(!text.is_empty());
    input(&mut app, KeyCode::Home, KeyModifiers::NONE, now);
    input(&mut app, KeyCode::Right, KeyModifiers::SHIFT, now);
    assert!(app.exact_visual());
    input(&mut app, KeyCode::Left, KeyModifiers::NONE, now);
    assert!(!app.exact_visual(), "moving without Shift ends it");
    input(&mut app, KeyCode::End, KeyModifiers::SHIFT, now);
    assert!(app.exact_visual());
    input(&mut app, KeyCode::Home, KeyModifiers::CONTROL, now);
    assert!(!app.exact_visual(), "the start of the document ends it");
    for key in [KeyCode::F(7), KeyCode::Down, KeyCode::Down] {
        input(&mut app, key, KeyModifiers::NONE, now);
    }
    // A selection from the menu stays while the arrows extend it.
    press(&mut app, ' ');
    press(&mut app, 'l');
    input(&mut app, KeyCode::Down, KeyModifiers::NONE, now);
    assert!(app.exact_visual());
    input(&mut app, KeyCode::Esc, KeyModifiers::NONE, now);
    input(&mut app, KeyCode::Char('a'), KeyModifiers::CONTROL, now);
    assert!(app.exact_visual());
}

#[test]
fn ctrl_with_hjkl_goes_to_the_pane_on_that_side() {
    let mut app = review_app();
    let go = |app: &mut App, keys: &str| {
        for ch in keys.chars() {
            input(
                app,
                KeyCode::Char(ch),
                KeyModifiers::CONTROL,
                Instant::now(),
            );
        }
        app.focus
    };
    assert_eq!(go(&mut app, "h"), Pane::Main);
    assert!(render(&mut app).contains("No pane on the left."));
    app.sidebar = true;
    app.context = true;
    app.drawer = true;
    assert_eq!(go(&mut app, "h"), Pane::Sidebar);
    assert_eq!(go(&mut app, "l"), Pane::Main);
    assert_eq!(go(&mut app, "l"), Pane::Context);
    assert_eq!(go(&mut app, "h"), Pane::Main, "one step, not two");
    assert_eq!(go(&mut app, "j"), Pane::Drawer);
    assert_eq!(go(&mut app, "k"), Pane::Main);
    assert_eq!(go(&mut app, "w"), Pane::Main);
    press(&mut app, 'h');
    assert_eq!(app.focus, Pane::Sidebar, "Ctrl-w h does the same");
    assert_eq!(go(&mut app, "l"), Pane::Main);
    // Side by side, the two versions are windows as well.
    app.context = false;
    app.sidebar = false;
    app.handle(Event::Resize(160, 36));
    text_line(&mut app);
    named(&mut app, "side_by_side");
    assert!(app.review.paired());
    named(&mut app, "review_current_column");
    app.sidebar = true;
    assert_eq!(go(&mut app, "h"), Pane::Main);
    assert_eq!(app.review.column(), crate::review::Side::Base);
    assert_eq!(go(&mut app, "l"), Pane::Main);
    assert_eq!(app.review.column(), crate::review::Side::Current);
    assert_eq!(go(&mut app, "hh"), Pane::Sidebar);
}

#[test]
fn the_file_list_follows_the_review_and_scrolls_with_the_wheel() {
    let mut app = review_app();
    app.handle(Event::Resize(120, 14));
    app.sidebar = true;
    let marked = |app: &mut App| {
        let width = usize::from(app.layout().sidebar.width);
        rows_of(app)
            .into_iter()
            .map(|row| row.chars().take(width).collect::<String>())
            .find(|row| row.starts_with('›'))
    };
    assert!(marked(&mut app).unwrap().contains("code-00.rs"));
    // Moving in the review moves the mark, also past the end of the list.
    named(&mut app, "review_last");
    let last = app.review.cursor().file;
    assert!(last > 10);
    let name = format!("code-{last:02}.rs");
    assert!(marked(&mut app).unwrap().contains(&name));
    // The wheel moves only the list. A click opens the row under the pointer.
    let cursor = app.review.cursor();
    for _ in 0..10 {
        mouse(&mut app, MouseEventKind::ScrollUp, 3, 4);
        render(&mut app);
    }
    assert_eq!((app.focus, app.review.cursor()), (Pane::Main, cursor));
    let screen = rows_of(&mut app);
    let left = |text: &str| {
        screen
            .iter()
            .position(|row| row.chars().take(25).collect::<String>().contains(text))
    };
    let row = left("code-01.rs").expect("the list is at its start") as u16;
    assert!(left(&name).is_none(), "{screen:?}");
    // The keyboard starts at the current file, and Enter opens another one.
    input(
        &mut app,
        KeyCode::Char('h'),
        KeyModifiers::CONTROL,
        Instant::now(),
    );
    assert_eq!(app.focus, Pane::Sidebar);
    assert!(marked(&mut app).unwrap().contains(&name));
    press(&mut app, 'k');
    input(&mut app, KeyCode::Enter, KeyModifiers::NONE, Instant::now());
    assert_eq!(
        (app.focus, app.review.cursor().file),
        (Pane::Main, last - 1)
    );
    for _ in 0..10 {
        mouse(&mut app, MouseEventKind::ScrollUp, 3, 4);
        render(&mut app);
    }
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), 3, row);
    assert_eq!(app.review.cursor().file, 1);
    // From the review, Space e first goes to the open list and then closes it.
    for (focus, open) in [
        (Pane::Sidebar, true),
        (Pane::Main, false),
        (Pane::Sidebar, true),
    ] {
        press(&mut app, ' ');
        press(&mut app, 'e');
        assert_eq!((app.focus, app.sidebar), (focus, open));
    }
}

#[test]
fn tab_walks_the_open_panes() {
    let mut app = review_app();
    let now = Instant::now();
    input(&mut app, KeyCode::Tab, KeyModifiers::NONE, now);
    assert!(render(&mut app).contains("No other pane is open"));
    named(&mut app, "toggle_sidebar");
    assert_eq!(app.focus, Pane::Sidebar);
    input(&mut app, KeyCode::Tab, KeyModifiers::NONE, now);
    assert_eq!(app.focus, Pane::Main);
    input(&mut app, KeyCode::BackTab, KeyModifiers::SHIFT, now);
    assert_eq!(app.focus, Pane::Sidebar);
}

#[test]
fn a_result_leaves_with_the_next_action_and_lasting_messages_return() {
    let mut app = review_app();
    app.checkpoint_notice = Some("Saved checkpoint 3".into());
    app.chat.status.unread = 2;
    // News is newer than the result.
    let message = app.message().unwrap();
    assert_eq!(message.text, "2 new messages.");
    assert_eq!(message.button.unwrap().0, "Open");
    named(&mut app, "review_up");
    app.checkpoint_notice = Some("Saved checkpoint 4".into());
    assert_eq!(app.message().unwrap().text, "Saved checkpoint 4");
    named(&mut app, "review_down");
    assert_eq!(app.message().unwrap().text, "2 new messages.");
    // Progress stays until its result replaces it.
    app.checkpoint_notice = Some("Capturing checkpoint…".into());
    named(&mut app, "review_up");
    assert_eq!(app.message().unwrap().text, "Capturing checkpoint…");
}

#[test]
fn the_message_button_has_one_key_and_a_click() {
    let mut app = review_app();
    app.handoff_notice = Some("The agent is gone".into());
    assert_eq!(app.message().unwrap().button.unwrap().0, "Connect");
    press(&mut app, '!');
    assert!(app.modal.is_some());

    let mut app = review_app();
    press(&mut app, '!');
    assert_eq!(app.message().unwrap().text, "This message has no button.");
}

#[test]
fn a_narrow_action_bar_keeps_the_menu_and_help() {
    let mut app = review_app();
    let mut bar = |width: u16, height: u16| {
        app.handle(Event::Resize(width, height));
        let backend = ratatui::backend::TestBackend::new(width, height);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal.draw(|frame| crate::ui::draw(frame, &app)).unwrap();
        let buffer = terminal.backend().buffer();
        (0..width)
            .map(|x| buffer[(x, height - 1)].symbol())
            .collect::<String>()
    };
    let wide = bar(100, 24);
    for label in [
        "[c Comment]",
        "Accept]",
        "Files]",
        "Send]",
        "Menu]",
        "Help]",
    ] {
        assert!(wide.contains(label), "{label} is missing from {wide}");
    }
    assert!(wide.ends_with("Help]"));
    let narrow = bar(45, 16);
    assert!(narrow.contains("Comment]") && narrow.contains("Send]"));
    assert!(!narrow.contains("Files]"));
    let small = bar(24, 8);
    assert!(small.contains("Menu]") && !small.contains("Send]"));
}

#[test]
fn a_failed_refresh_offers_a_retry_and_a_reload_result_has_no_button() {
    let mut app = review_app();
    app.config_notice = Some("Configuration reloaded".into());
    assert_eq!(app.message().unwrap().button, None);
    named(&mut app, "review_down");
    assert_eq!(app.message(), None);

    app.config_notice = Some(crate::config::KEPT_NOTICE.into());
    named(&mut app, "review_up");
    assert_eq!(app.message().unwrap().button.unwrap().0, "Reload");
    app.config_notice = None;

    app.repository_failed = true;
    app.repository_notice = Some("source.rs: not found".into());
    app.checkpoint_notice = Some("Saved checkpoint 1".into());
    let message = app.message().unwrap();
    assert_eq!(message.text, "source.rs: not found");
    assert_eq!(message.button.unwrap().0, "Retry");
}

#[test]
fn a_background_result_is_newer_than_messages_that_were_waiting() {
    let mut app = review_app();
    app.note_result();
    app.chat.status.unread = 1;
    app.checkpoint_notice = Some("Captured checkpoint #1".into());
    app.note_result();
    assert_eq!(app.message().unwrap().text, "Captured checkpoint #1");
    app.chat.status.unread = 2;
    app.note_result();
    assert_eq!(app.message().unwrap().text, "2 new messages.");
}

#[test]
fn the_top_line_keeps_the_place_and_the_agent_when_it_gets_narrow() {
    let mut app = review_app();
    let top = |app: &mut App, width: u16| {
        app.handle(Event::Resize(width, 20));
        let backend = ratatui::backend::TestBackend::new(width, 20);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| app.set_hit_map(crate::ui::draw_with_hits(frame, app)))
            .unwrap();
        let buffer = terminal.backend().buffer();
        (0..width)
            .map(|x| buffer[(x, 0)].symbol())
            .collect::<String>()
    };
    let place = app.place().0;
    let wide = top(&mut app, 100);
    assert!(wide.starts_with(&place) && wide.contains("Review") && wide.contains(" files"));
    let narrow = top(&mut app, 60);
    assert!(narrow.contains("Review") && narrow.ends_with("[Connect agent]"));
    // Progress opens the activity view.
    let wide = top(&mut app, 100);
    let column = wide[..wide.find(" files").unwrap()].chars().count() as u16;
    mouse(&mut app, MouseEventKind::Down(MouseButton::Left), column, 0);
    assert!(matches!(app.modal, Some(Modal::Activity(_))));
}

#[test]
fn the_first_start_asks_for_a_key_set_and_leaves_no_question_later() {
    let mut app = review_app();
    app.settings = crate::config::Sources::new(crate::config::Options::default(), &app.workspace)
        .unwrap()
        .load(&app.workspace, &tokio_util::sync::CancellationToken::new())
        .unwrap();
    app.ask_keys();
    assert!(render(&mut app).contains("How do you want to work?"));
    input(&mut app, KeyCode::Esc, KeyModifiers::NONE, Instant::now());
    assert!(app.modal.is_none());
    app.ask_keys();
    assert_eq!(
        press(&mut app, 'v'),
        Update::RememberKeys(crate::config::KeySet::Vim)
    );

    let origin = app.settings.provenance.get_mut("keymap.keys").unwrap();
    origin.layer = "remembered";
    app.ask_keys();
    assert!(app.modal.is_none());
}

#[test]
fn all_actions_finds_commands_by_common_words() {
    for (word, command) in [
        ("revert", Command::AskRevert),
        ("comment", Command::Directive),
        ("approve", Command::ReviewAcceptHunk),
        ("handoff", Command::Handoffs),
    ] {
        let mut app = review_app();
        app.open_help(word);
        let Some(Modal::Help(dialog)) = &app.modal else {
            panic!("all actions must open");
        };
        let found: Vec<_> = dialog
            .results
            .iter()
            .take(8)
            .map(|index| dialog.entries[*index].action.command)
            .collect();
        assert!(found.contains(&command), "{word}: {found:?}");
    }
}

#[test]
fn sending_continues_after_an_agent_was_connected_for_it() {
    let mut app = review_app();
    named(&mut app, "send");
    let Some(Modal::Handoff(handoff::Dialog::NoAgent { .. })) = app.modal else {
        panic!("sending needs an agent first")
    };
    // Leaving the window ends it.
    input(&mut app, KeyCode::Esc, KeyModifiers::NONE, Instant::now());
    app.send_after_agent = Some(0);
    app.continue_send();
    assert!(app.modal.is_none());

    let observation = crate::agent::Observation::read(
        br#"{"version":1,"adapter":"native","provider":"native","instance":"one","label":"Agent","workspace":"/demo","target":{"id":"one","kind":"native","fields":{"session":"one"}}}"#
            .as_slice(),
    )
    .unwrap();
    app.repository.as_mut().unwrap().binding = Some(crate::store::AgentBinding {
        id: 1,
        workspace_id: "demo".into(),
        session: "default".into(),
        observation,
    });
    app.continue_send();
    assert!(matches!(
        app.modal,
        Some(Modal::Handoff(handoff::Dialog::Draft(_)))
    ));
    assert!(app.send_after_agent.is_none());
    // The form asks what it would send exactly once.
    assert!(app.handoff_contents().is_some());
    assert!(app.handoff_contents().is_none());
}

#[test]
fn accepted_changes_leave_the_screen_and_everything_can_be_accepted() {
    use super::directives::Request;
    let mut app = review_app();
    app.handle(Event::Resize(120, 40));
    named(&mut app, "toggle_sidebar");
    let accepted = |app: &mut App, update| {
        let Update::Directive(Request::Mark {
            ids, accept: true, ..
        }) = update
        else {
            panic!("{update:?}")
        };
        app.directives
            .marks
            .extend(ids.iter().map(|id| crate::store::ReviewMark {
                hunk_id: id.clone(),
                state: crate::store::ReviewState::Accepted,
            }));
        ids.len()
    };
    app.focus = Pane::Main;
    named(&mut app, "review_next_change");
    let update = press(&mut app, 'a');
    assert_eq!(accepted(&mut app, update), 1);
    // The cursor goes on, and neither the review nor the list has the file.
    assert_eq!(app.review.cursor().file, 1);
    assert!(!render(&mut app).contains("code-00.rs"));
    named(&mut app, "show_accepted");
    assert!(render(&mut app).contains("code-00.rs"));
    named(&mut app, "show_accepted");
    assert!(!render(&mut app).contains("code-00.rs"));

    // Whole files have the same changes.
    let document = explore::Document::from_bytes(
        "code-01.rs".into(),
        "shared\n東京\ncontext\n".as_bytes(),
        None,
        &CancellationToken::new(),
    );
    app.explore.document = Some(Box::new(document.unwrap()));
    app.explore.mode = explore::MajorMode::Explore;
    app.explore.line = 1;
    assert!(render(&mut app).contains("[a Accept]"));
    let update = press(&mut app, 'a');
    assert_eq!(accepted(&mut app, update), 1);
    app.explore.mode = explore::MajorMode::Review;

    // A file that a jump has shown goes at once as well.
    let view = app.repository.as_ref().unwrap();
    app.review.select_file(&view.review, 2, 30);
    assert!(render(&mut app).contains("code-02.rs"));
    let update = press(&mut app, 'A');
    assert_eq!(accepted(&mut app, update), 1);
    assert!(!render(&mut app).contains("code-02.rs"));
    // A jump to it shows it until the next one.
    let view = app.repository.as_ref().unwrap();
    app.review.select_file(&view.review, 2, 30);
    assert!(render(&mut app).contains("code-02.rs"));
    let view = app.repository.as_ref().unwrap();
    app.review.select_file(&view.review, 3, 30);
    assert!(!render(&mut app).contains("code-02.rs"));

    assert_eq!(named(&mut app, "accept_all"), Update::Redraw);
    let screen = render(&mut app);
    assert!(screen.contains("Accepts 17 changes"), "{screen}");
    let update = input(&mut app, KeyCode::Enter, KeyModifiers::NONE, Instant::now());
    assert_eq!(accepted(&mut app, update), 17);
    let screen = render(&mut app);
    assert!(screen.contains("Everything is accepted."), "{screen}");
    assert!(screen.contains("Finish review"), "{screen}");
    named(&mut app, "show_accepted");
    assert!(render(&mut app).contains("code-00.rs"));
}

#[test]
fn protected_regions_are_listed_compared_and_released() {
    use super::directives::Request;
    use crate::{
        packet::{LineRange, ProtectedRegion},
        review::protection::{Entry, Span, Status},
        store::{DirectiveEvidence, StoredProtection},
    };
    let mut app = review_app();
    app.handle(Event::Resize(120, 40));
    app.focus = Pane::Main;
    assert!(app.protection_summary().is_none());
    // A header has no text to protect.
    named(&mut app, "review_first");
    named(&mut app, "protect");
    assert!(app.directives.notice.take().is_some());
    named(&mut app, "review_next_change");
    let Update::Directive(Request::Protect(capture)) = named(&mut app, "protect") else {
        panic!("{}", render(&mut app))
    };
    let location = capture.location.clone();
    assert_eq!(location.range, Some(LineRange { start: 2, end: 2 }));
    assert_eq!(location.excerpt.as_deref(), Some("東京\n"));

    let entry = |id: &str, status| Entry {
        saved: StoredProtection {
            region: ProtectedRegion {
                id: id.into(),
                location: location.clone(),
            },
            evidence: DirectiveEvidence {
                document: String::new(),
                before: String::new(),
                after: String::new(),
                syntax_key: None,
            },
        },
        status,
    };
    app.repository.as_mut().unwrap().protections = vec![
        entry(
            "p-1",
            Status::Changed(Some(Span {
                bytes: 7..11,
                line: 2,
                observed: "OTHER_TEXT\n".into(),
            })),
        ),
        entry("p-2", Status::Verified(location.clone())),
        entry("p-3", Status::Removed),
    ];
    assert!(app.protection_summary().is_some());
    named(&mut app, "protections");
    let screen = render(&mut app);
    assert!(screen.contains("code-00.rs"), "{screen}");
    // The comparison has the protected text and what is there now.
    input(&mut app, KeyCode::Enter, KeyModifiers::NONE, Instant::now());
    let screen = render(&mut app);
    assert!(screen.contains("OTHER_TEXT"), "{screen}");
    for _ in 0..40 {
        press(&mut app, 'j');
    }
    for _ in 0..40 {
        press(&mut app, 'k');
    }
    assert!(render(&mut app).contains("OTHER_TEXT"));
    assert!(matches!(press(&mut app, 'r'), Update::Reject(_)));
    app.modal = None;
    app.reject_ticket = None;

    named(&mut app, "protections");
    press(&mut app, 'j');
    assert_eq!(
        press(&mut app, 'x'),
        Update::Directive(Request::Unprotect("p-2".into()))
    );
    assert!(app.modal.is_none());
    assert_eq!(
        named(&mut app, "unprotect p-3"),
        Update::Directive(Request::Unprotect("p-3".into()))
    );
    named(&mut app, "protections");
    assert!(matches!(press(&mut app, 'o'), Update::Explore(_)));
    assert!(app.modal.is_none());

    // The command line completes the names.
    press(&mut app, ':');
    app.handle(Event::Paste("unprotect p-".into()));
    input(&mut app, KeyCode::Tab, KeyModifiers::NONE, Instant::now());
    assert!(render(&mut app).contains("unprotect p-1"));
    input(
        &mut app,
        KeyCode::BackTab,
        KeyModifiers::NONE,
        Instant::now(),
    );
    assert!(render(&mut app).contains("unprotect p-3"));
}

#[test]
fn a_jump_by_label_goes_to_text_on_the_screen() {
    let mut app = review_app();
    app.handle(Event::Resize(120, 40));
    app.focus = Pane::Main;
    text_line(&mut app);
    render(&mut app);
    let start = app.review.cursor();
    let line = |app: &App| {
        app.source_line_in(Pane::Main)
            .map(|text| text.trim_end().to_owned())
    };

    // What is not there leaves the cursor, and so does Escape.
    for ch in "szzz".chars() {
        press(&mut app, ch);
    }
    input(&mut app, KeyCode::Esc, KeyModifiers::NONE, Instant::now());
    assert_eq!(app.review.cursor(), start);

    for ch in "sconx".chars() {
        press(&mut app, ch);
    }
    input(
        &mut app,
        KeyCode::Backspace,
        KeyModifiers::NONE,
        Instant::now(),
    );
    render(&mut app);
    // The labels begin with `a` and `s`.
    press(&mut app, 's');
    assert_eq!(line(&app).as_deref(), Some("context"));
    assert_eq!(app.review.cursor().file, 1);

    // A character in the line, the next one and back.
    press(&mut app, '0');
    for (key, byte) in [('f', 0), ('t', 3), (';', 6), (',', 3)] {
        press(&mut app, key);
        if key == 'f' {
            continue;
        }
        assert_eq!(app.caret_byte(Pane::Main), byte, "{key}");
    }
    assert_eq!(line(&app).as_deref(), Some("context"));
}

#[test]
fn vim_motions_and_selections_work_in_whole_files() {
    let mut app = review_app();
    app.handle(Event::Resize(120, 40));
    app.focus = Pane::Main;
    let text = "  let value = call(alpha, beta);\ngamma delta gamma\nlast\n";
    let document = explore::Document::from_bytes(
        "code-01.rs".into(),
        text.as_bytes(),
        None,
        &CancellationToken::new(),
    );
    app.explore.document = Some(Box::new(document.unwrap()));
    app.explore.mode = explore::MajorMode::Explore;
    let type_keys = |app: &mut App, keys: &str| {
        app.explore.set_line(0, 30);
        let mut update = press(app, '0');
        for ch in keys.chars() {
            update = press(app, ch);
        }
        update
    };
    for (keys, line, byte) in [
        ("^", 0, 2),
        ("$", 0, 31),
        ("3l", 0, 3),
        ("20|", 0, 19),
        ("w", 0, 2),
        ("ww", 0, 6),
        ("2W", 0, 6),
        ("e", 0, 4),
        ("$b", 0, 30),
        ("$2b", 0, 26),
        ("$ge", 0, 29),
        ("fa", 0, 7),
        ("tv", 0, 5),
        ("$Fc", 0, 14),
        ("f(%", 0, 30),
        ("f(%%", 0, 18),
        ("j*", 1, 12),
        ("j*#", 1, 0),
        ("2G", 1, 0),
        ("G", 2, 0),
        ("Ggg", 0, 0),
    ] {
        type_keys(&mut app, keys);
        input(&mut app, KeyCode::Esc, KeyModifiers::NONE, Instant::now());
        let place = (app.explore.line, app.caret_byte(Pane::Main));
        assert_eq!(place, (line, byte), "{keys}");
    }
    for (keys, copied) in [
        ("wwviwy", "value"),
        ("vey", "  let"),
        // The other end moves.
        ("wwveohhy", "t value"),
        ("jyy", "gamma delta gamma\n"),
        ("jVjy", "gamma delta gamma\nlast\n"),
    ] {
        assert_eq!(
            type_keys(&mut app, keys),
            Update::Yank(copied.into()),
            "{keys}"
        );
    }
}

#[test]
fn a_reference_opens_the_file_the_version_or_the_link() {
    use crate::packet::{CheckedInput, Reference, ReferenceKind, RepoPath};
    let mut app = review_app();
    app.handle(Event::Resize(120, 40));
    let reference = |label: &str, path: bool| Reference {
        kind: ReferenceKind::Specification,
        id: label.into(),
        label: label.into(),
        version: None,
        path: path.then(|| RepoPath::from_relative(Path::new("docs/spec.md")).unwrap()),
        url: (!path).then(|| "https://example.com/spec".into()),
        checked_input: None,
        outcome: None,
        note: None,
    };
    assert_eq!(named(&mut app, "references"), Update::References);
    let mut checked = reference("CHECKED", true);
    checked.checked_input = Some(CheckedInput::Checkpoint { id: 4 });
    app.references.entries = vec![reference("FILE", true), checked, reference("LINK", false)];
    let screen = render(&mut app);
    for label in ["FILE", "CHECKED", "LINK"] {
        assert!(screen.contains(label), "{screen}");
    }
    let choose = |app: &mut App, row: usize| {
        app.modal = Some(Modal::References);
        app.references.selected = 0;
        for _ in 0..row {
            press(app, 'j');
        }
        input(app, KeyCode::Enter, KeyModifiers::NONE, Instant::now())
    };
    assert!(matches!(
        choose(&mut app, 0),
        Update::Explore(explore::Request::Open(source)) if source.path == Path::new("docs/spec.md")
    ));
    assert!(app.modal.is_none());
    assert!(matches!(
        choose(&mut app, 1),
        Update::Explore(explore::Request::OpenSnapshot(_, 4))
    ));
    // The last row stays the last one.
    assert_eq!(
        choose(&mut app, 9),
        Update::OpenLink("https://example.com/spec".into())
    );
}

#[test]
fn the_list_of_comments_edits_finishes_and_moves_one() {
    use super::directives::{Entry, Request};
    use crate::{
        packet::{Directive, DirectiveKind},
        store::{DirectiveStatus, StoredDirective},
    };
    let mut app = review_app();
    app.handle(Event::Resize(120, 40));
    app.focus = Pane::Main;
    text_line(&mut app);
    press(&mut app, 'c');
    let Some(Modal::DirectiveDraft(draft)) = app.modal.take() else {
        panic!("no window for a comment")
    };
    let location = draft.reference().unwrap().clone();
    let entry = |id: &str, text: &str| Entry {
        saved: StoredDirective {
            directive: Directive {
                id: id.into(),
                kind: DirectiveKind::Fix,
                location: location.clone(),
                instruction: text.into(),
            },
            status: DirectiveStatus::Open,
            evidence: None,
            original_location: None,
            delivery_version: 3,
        },
        attached: Some(location.clone()),
        rewritten: false,
    };
    app.directives.entries = vec![entry("d-1", "FIRST_NOTE"), entry("d-2", "SECOND_NOTE")];
    // Two comments of one line give a list.
    let open = |app: &mut App| {
        app.modal = None;
        press(app, 'c');
        assert!(matches!(app.modal, Some(Modal::Directives { .. })));
    };
    open(&mut app);
    let screen = render(&mut app);
    assert!(screen.contains("FIRST_NOTE") && screen.contains("SECOND_NOTE"));
    press(&mut app, 'j');
    press(&mut app, 'j');
    assert_eq!(
        press(&mut app, 'd'),
        Update::Directive(Request::Resolution {
            id: "d-2".into(),
            version: 3,
            status: DirectiveStatus::Resolved,
        })
    );
    open(&mut app);
    input(&mut app, KeyCode::Enter, KeyModifiers::NONE, Instant::now());
    assert!(render(&mut app).contains("FIRST_NOTE"));
    let update = input(&mut app, KeyCode::Enter, KeyModifiers::NONE, Instant::now());
    assert!(matches!(update, Update::Directive(Request::Save(draft)) if draft.id() == Some("d-1")));

    // `n` starts another one for the same line.
    open(&mut app);
    press(&mut app, 'n');
    assert!(matches!(&app.modal, Some(Modal::DirectiveDraft(draft)) if draft.id().is_none()));

    // A comment moves to the line that is chosen next.
    open(&mut app);
    input(
        &mut app,
        KeyCode::Char('t'),
        KeyModifiers::ALT,
        Instant::now(),
    );
    assert!(app.modal.is_none());
    let update = press(&mut app, 'c');
    assert!(
        matches!(&update, Update::Directive(Request::Reattach { id, version: 3, .. }) if id == "d-1"),
        "{update:?}"
    );
}

#[test]
fn a_draft_of_an_editor_comes_back_only_when_nothing_gets_lost() {
    let mut app = review_app();
    app.handle(Event::Resize(120, 40));
    app.focus = Pane::Main;
    text_line(&mut app);
    let control = |app: &mut App, ch: char| {
        input(
            app,
            KeyCode::Char(ch),
            KeyModifiers::CONTROL,
            Instant::now(),
        )
    };
    let body = |app: &App| match &app.modal {
        Some(Modal::DirectiveDraft(draft)) => draft.instruction.clone(),
        other => panic!("{other:?}"),
    };
    press(&mut app, 'c');
    app.handle(Event::Paste("one\ntwo".into()));
    control(&mut app, 'r');
    assert_eq!(
        app.composer_notice.as_deref(),
        Some("No external draft to import")
    );
    let Update::Editor(request) = control(&mut app, 'e') else {
        panic!("{:?}", app.composer_notice)
    };
    assert!(request.draft);
    assert_eq!((request.line, request.byte), (1, 3));
    assert_eq!(std::fs::read_to_string(&request.path).unwrap(), "one\ntwo");
    // The same text uses the same file again.
    let Update::Editor(again) = control(&mut app, 'e') else {
        panic!("{:?}", app.composer_notice)
    };
    assert_eq!(again.path, request.path);

    // The window was edited too, so one of the texts would get lost.
    std::fs::write(&request.path, "from\r\neditor").unwrap();
    press(&mut app, '!');
    control(&mut app, 'r');
    assert_eq!(body(&app), "one\ntwo!");
    assert!(
        app.composer_notice
            .as_deref()
            .unwrap()
            .contains("Local draft changed")
    );
    control(&mut app, 'e');
    assert!(
        app.composer_notice
            .as_deref()
            .unwrap()
            .contains("Import the previous draft")
    );
    input(
        &mut app,
        KeyCode::Backspace,
        KeyModifiers::NONE,
        Instant::now(),
    );

    // Text that cannot be a comment stays in its file.
    let large = "x".repeat(17 * 1024);
    for (text, reason) in [("bad\u{1b}[0m", "control characters"), (&large, "16 KiB")] {
        std::fs::write(&request.path, text).unwrap();
        control(&mut app, 'r');
        assert_eq!(body(&app), "one\ntwo");
        assert!(app.composer_notice.as_deref().unwrap().contains(reason));
    }
    std::fs::write(&request.path, "from\r\neditor").unwrap();
    control(&mut app, 'r');
    assert_eq!(body(&app), "from\neditor");
    assert!(!request.path.exists());
}

#[test]
fn the_line_menu_opens_an_editor_without_an_adapter() {
    let mut app = review_app();
    app.handle(Event::Resize(120, 40));
    app.focus = Pane::Main;
    text_line(&mut app);
    assert!(app.settings.editor.is_none());
    assert_eq!(
        app.action_reason(crate::config::Command::OpenEditor),
        None,
        "VISUAL and EDITOR are enough"
    );
}

#[test]
fn select_all_takes_the_file_at_the_cursor_and_not_one_line() {
    let mut app = review_app();
    app.handle(Event::Resize(120, 40));
    app.settings.keymap = crate::config::Keymap::for_set(crate::config::KeySet::Classic);
    app.focus = Pane::Main;
    let view = app.repository.as_ref().unwrap();
    app.review.select_file(&view.review, 1, 30);
    named(&mut app, "review_next_change");
    let file = app.review.cursor().file;
    assert_eq!(file, 1);
    input(
        &mut app,
        KeyCode::Char('a'),
        KeyModifiers::CONTROL,
        Instant::now(),
    );
    assert_eq!(app.review.cursor().file, file);
    let Update::Yank(text) = named(&mut app, "visual_yank") else {
        panic!("nothing is selected: {}", render(&mut app))
    };
    assert!(text.lines().count() > 1, "{text}");
}

#[test]
fn a_step_of_undo_stays_when_it_could_not_be_saved() {
    use super::directives::Request;
    let mut app = review_app();
    app.handle(Event::Resize(120, 40));
    app.focus = Pane::Main;
    let accept = |app: &mut App| {
        named(app, "review_next_change");
        let Update::Directive(Request::Mark { ids, .. }) = press(app, 'a') else {
            panic!("nothing was accepted")
        };
        ids
    };
    let older = accept(&mut app);
    let newer = accept(&mut app);
    let undo = |app: &mut App| {
        let Update::Directive(Request::Mark { ids, accept, .. }) = press(app, 'u') else {
            panic!("nothing was taken back")
        };
        assert!(!accept);
        ids
    };
    assert_eq!(undo(&mut app), newer);
    app.directive_write_failed(std::io::Error::other("disk full"), None);
    assert_eq!(undo(&mut app), newer);
    assert_eq!(undo(&mut app), older);
}

#[test]
fn code_questions_are_in_the_menu_and_go_by_name_without_a_server() {
    use super::search::{Batch, Scope, Status};
    let mut app = review_app();
    app.handle(Event::Resize(120, 50));
    named(&mut app, "menu");
    let screen = render(&mut app);
    for text in [
        "Code",
        "D Definition",
        "R References…",
        "I Implementations…",
    ] {
        assert!(screen.contains(text), "{text}: {screen}");
    }
    app.modal = None;
    app.focus = Pane::Main;
    text_line(&mut app);
    let done = || Status::Ready {
        result_limit: false,
        scan_limit: false,
        skipped: 0,
    };
    let picker = |app: &App| {
        let picker = app.search.picker.as_ref().unwrap();
        (picker.id, picker.scope, picker.query.clone())
    };
    press(&mut app, 'g');
    press(&mut app, 'd');
    let (id, scope, name) = picker(&app);
    assert_eq!(scope, Scope::Definitions);
    assert!(!name.is_empty());
    // Without a definition the uses are the next best answer, and it says so.
    app.picker_batch(Batch::Done(id, done()));
    let (_, scope, uses) = picker(&app);
    assert_eq!((scope, uses), (Scope::Uses, name.clone()));
    let screen = render(&mut app);
    assert!(screen.contains("No definition found"), "{screen}");
    assert!(screen.contains("no language server"), "{screen}");
    input(&mut app, KeyCode::Esc, KeyModifiers::NONE, Instant::now());
    app.modal = None;

    app.settings.keymap = crate::config::Keymap::for_set(crate::config::KeySet::Classic);
    input(
        &mut app,
        KeyCode::F(12),
        KeyModifiers::SHIFT,
        Instant::now(),
    );
    assert_eq!(picker(&app).1, Scope::Uses);
    app.modal = None;
    input(&mut app, KeyCode::F(12), KeyModifiers::NONE, Instant::now());
    assert_eq!(picker(&app).1, Scope::Definitions);
    // One definition opens at once.
    let (id, ..) = picker(&app);
    let hit = super::search::Hit {
        location: super::search::Location::Live {
            path: "code-01.rs".into(),
            line: Some(1),
            byte: 0,
            identity: None,
        },
        snippet: String::new(),
    };
    app.picker_batch(Batch::Hits(id, vec![hit]));
    app.picker_batch(Batch::Done(id, done()));
    assert!(app.search.picker.is_none() && app.modal.is_none());
}

#[test]
fn the_file_list_shows_the_files_of_every_worktree() {
    use super::{file_list::FileRow, repository::RepositoryRequest};

    fn labels(app: &App) -> Vec<String> {
        let label = |row: &FileRow| format!("{}{}", "  ".repeat(row.depth), row.label);
        app.file_rows().iter().map(label).collect()
    }
    let area = tempfile::tempdir().unwrap();
    let other = area.path().canonicalize().unwrap().join("other");
    std::fs::create_dir_all(other.join("src")).unwrap();
    let git = |args: &[&str]| {
        let done = std::process::Command::new("git")
            .arg("-C")
            .arg(&other)
            .args(["-c", "user.name=a", "-c", "user.email=a@example.invalid"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .unwrap();
        assert!(done.status.success(), "{done:?}");
    };
    std::fs::write(other.join("same.rs"), "same\n").unwrap();
    git(&["init", "--quiet"]);
    git(&["add", "."]);
    git(&["commit", "--quiet", "-m", "fixture"]);
    std::fs::write(other.join("src/new.rs"), "new\n").unwrap();

    let mut app = review_app();
    app.handle(Event::Resize(120, 40));
    app.repository.as_mut().unwrap().worktrees[1]
        .root
        .clone_from(&other);
    named(&mut app, "all_worktrees");
    let rows = labels(&app);
    assert_eq!(rows[0], "demo · 20");
    assert_eq!(rows[1], "  code-00.rs");
    // Another worktree starts closed, and the unavailable one is left out.
    assert_eq!(rows.last().unwrap(), "other");
    assert!(app.file_list_job(Instant::now().into()).is_none());

    press(&mut app, 'G');
    press(&mut app, 'l');
    assert_eq!(labels(&app).last().unwrap(), "  Reading…");
    let read = |app: &mut App| {
        let job = app.file_list_job(Instant::now().into()).unwrap();
        let ticket = crate::domain::Ticket {
            workspace: app.repository_version,
            request: 1,
        };
        app.auxiliary.files.ticket = Some(ticket);
        assert!(app.file_list_read(ticket, job.run(&CancellationToken::new())));
    };
    read(&mut app);
    let tail = |app: &App| {
        let rows = labels(app);
        rows[21..].to_vec()
    };
    assert_eq!(tail(&app), ["other · 1", "  src/", "    new.rs"]);
    named(&mut app, "all_files");
    assert_eq!(tail(&app)[1..], ["  Reading…"]);
    read(&mut app);
    assert_eq!(tail(&app)[1..], ["  src/", "  same.rs"]);

    // A file there opens with its worktree, and the choices stay.
    press(&mut app, 'G');
    let update = input(&mut app, KeyCode::Enter, KeyModifiers::NONE, Instant::now());
    assert!(
        matches!(update, Update::Repository(RepositoryRequest::Worktree(2))),
        "{update:?}"
    );
    let files = std::mem::take(&mut app.auxiliary.files);
    let files = files.moved(std::path::Path::new("/demo"), &other);
    assert!(files.all && files.worktrees);
    app.auxiliary.files = files;
    app.repository.as_mut().unwrap().comparison = {
        let mut comparison = (*app.repository.as_ref().unwrap().comparison).clone();
        comparison.workspace.root.clone_from(&other);
        comparison.into()
    };
    let request = app.file_list_arrived();
    assert!(
        matches!(&request, Some(explore::Request::Open(request)) if request.path == Path::new("same.rs")),
        "{request:?}"
    );
    // The worktree that was left stays open.
    assert_eq!(labels(&app)[1], "  Reading…");
}

#[test]
fn key_hints_stand_in_the_lower_right_corner_and_fit_a_low_screen() {
    for (width, height) in [(110, 30), (80, 18)] {
        let mut app = review_app();
        app.handle(Event::Resize(width, height));
        press(&mut app, ' ');
        app.input_tick(Instant::now() + Duration::from_millis(400));
        let rows = rows_of(&mut app);
        let screen = rows.join("\n");
        for label in ["Space  Jump", "x  Whole files", "q  Quit"] {
            assert!(screen.contains(label), "{label}: {screen}");
        }
        assert!(rows[1].starts_with("code-00.rs"), "{screen}");
        let last = &rows[usize::from(height) - 3];
        assert!(last.trim_end().ends_with('╯'), "{screen}");
    }
}

#[test]
fn whole_files_open_at_the_review_line_and_show_what_changed() {
    use crate::{app::explore::MajorMode, config::invocation::Invocation};
    let mut app = review_app();
    let ready = |app: &mut App, name: &str| {
        let text = "shared\n東京\ncontext\n";
        let document = super::explore::Document::from_bytes(
            name.into(),
            text.as_bytes(),
            None,
            &CancellationToken::new(),
        );
        app.explore.document = Some(Box::new(document.unwrap()));
        app.explore.mode = MajorMode::Explore;
    };
    let request = |update| match update {
        Update::Explore(explore::Request::Open(request)) => (request.path, request.line),
        other => panic!("{other:?}"),
    };
    // The change header leads to the changed line, and a removed line to the next.
    press(&mut app, 'j');
    let switch = Invocation::plain(Command::SwitchMode);
    let expected = (PathBuf::from("code-00.rs"), 1);
    assert_eq!(request(app.invoke(switch.clone())), expected);
    press(&mut app, 'j');
    press(&mut app, 'j');
    assert_eq!(request(app.invoke(switch.clone())), expected);

    ready(&mut app, "code-00.rs");
    app.explore.set_line(0, 10);
    let rows = rows_of(&mut app);
    let screen = rows.join("\n");
    assert!(screen.contains("change 0 of 1"), "{screen}");
    assert!(!screen.contains("old"), "{screen}");
    assert!(rows.iter().any(|row| row.contains("2~│ 東")), "{screen}");

    let next = Invocation::plain(Command::ReviewNextHunk);
    app.invoke(next.clone());
    assert_eq!(app.explore.line, 1);
    assert_eq!(request(app.invoke(next)), (PathBuf::from("code-01.rs"), 1));

    // The file list keeps the view.
    named(&mut app, "toggle_sidebar");
    app.focus = Pane::Sidebar;
    app.auxiliary.files.selected = "code-05.rs".into();
    let choose = Invocation::plain(Command::Choose);
    assert_eq!(
        request(app.invoke(choose)),
        (PathBuf::from("code-05.rs"), 1)
    );
    app.focus = Pane::Main;

    // Back in the review the cursor is on the line that was read.
    ready(&mut app, "code-03.rs");
    app.explore.set_line(1, 10);
    app.invoke(switch);
    assert_eq!(app.explore.mode, MajorMode::Review);
    let cursor = app.review.cursor();
    let file = &app.repository.as_ref().unwrap().review.files[cursor.file];
    assert_eq!(file.path, PathBuf::from("code-03.rs"));
    assert_eq!(file.row_line(cursor.row).unwrap().current, Some(1));
}

#[test]
fn dividers_move_with_the_mouse_and_with_keys() {
    let mut app = review_app();
    app.handle(Event::Resize(120, 24));
    named(&mut app, "side_by_side");
    let content = app.layout().content(Pane::Main);
    let left = app.left_column(content.width);
    assert_eq!(left, (content.width - 1) / 2);
    // Down to the source rows, where the columns have a divider.
    press(&mut app, 'j');
    press(&mut app, 'j');
    let divider = |app: &mut App| {
        let rows = rows_of(app);
        let row = rows.iter().find(|row| row.contains("shared")).unwrap();
        let cells = row.chars().collect::<Vec<_>>();
        cells.iter().position(|cell| *cell == '│').unwrap() as u16
    };
    let start = divider(&mut app);
    assert_eq!(start, content.x + left);
    let row = rows_of(&mut app)
        .iter()
        .position(|row| row.contains("shared"))
        .unwrap() as u16;
    mouse(
        &mut app,
        MouseEventKind::Down(MouseButton::Left),
        start,
        row,
    );
    mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), 80, row);
    assert_eq!(divider(&mut app), 80);
    // One column always stays readable, and the way back starts at once.
    mouse(&mut app, MouseEventKind::Drag(MouseButton::Left), 119, row);
    assert_eq!(app.left_column(content.width), content.width - 17);
    mouse(&mut app, MouseEventKind::Up(MouseButton::Left), 119, row);

    let keys = |app: &mut App, key: char| {
        input(
            app,
            KeyCode::Char('w'),
            KeyModifiers::CONTROL,
            Instant::now(),
        );
        press(app, key);
    };
    keys(&mut app, '=');
    assert_eq!(divider(&mut app), start);
    // The column of the cursor grows, whichever it is.
    let side = app.review.column();
    keys(&mut app, '>');
    let grown = divider(&mut app);
    assert_eq!(grown > start, side == crate::review::Side::Base);
    keys(&mut app, '<');
    assert_eq!(divider(&mut app), start);

    named(&mut app, "side_by_side");
    named(&mut app, "toggle_sidebar");
    let width = app.layout().sidebar.width;
    assert_eq!(app.focus, Pane::Sidebar);
    keys(&mut app, '>');
    assert_eq!(app.layout().sidebar.width, width + 4);
    app.focus = Pane::Main;
    keys(&mut app, '>');
    keys(&mut app, '>');
    assert_eq!(app.layout().sidebar.width, width - 4);
}

#[test]
fn the_file_list_shows_changed_or_all_files_as_a_tree_or_a_list() {
    let mut app = review_app();
    app.handle(Event::Resize(120, 24));
    let view = app.repository.as_mut().unwrap();
    let mut files: Vec<PathBuf> = view
        .review
        .files
        .iter()
        .map(|file| file.path.clone())
        .collect();
    files.extend(["docs/guide/a.md", "docs/guide/b.md", "lib/deep/x.rs"].map(PathBuf::from));
    view.files = files.into();
    let list = |app: &mut App| {
        let width = usize::from(app.layout().sidebar.width) - 1;
        rows_of(app)[2..]
            .iter()
            .map(|row| {
                row.chars()
                    .take(width)
                    .collect::<String>()
                    .trim_end()
                    .to_owned()
            })
            .collect::<Vec<_>>()
    };
    let key = |app: &mut App, code| input(app, code, KeyModifiers::NONE, Instant::now());
    named(&mut app, "all_files");
    assert_eq!(app.focus, Pane::Sidebar);
    // Folders come first and are closed. A changed file has a mark.
    press(&mut app, 'g');
    press(&mut app, 'g');
    let rows = list(&mut app);
    assert_eq!(
        rows[..3],
        ["›  ▸ docs/guide/", "   ▸ lib/deep/", " ~   code-00.rs"]
    );
    // l opens a folder and goes into it, and h goes back and closes it.
    press(&mut app, 'l');
    assert_eq!(list(&mut app)[..2], ["›  ▾ docs/guide/", "       a.md"]);
    press(&mut app, 'l');
    assert_eq!(list(&mut app)[1], "›      a.md");
    key(&mut app, KeyCode::Left);
    assert!(list(&mut app)[0].starts_with('›'));
    press(&mut app, 'h');
    assert_eq!(list(&mut app)[..2], ["›  ▸ docs/guide/", "   ▸ lib/deep/"]);
    // An unchanged file opens as a whole.
    press(&mut app, 'l');
    press(&mut app, 'j');
    let update = key(&mut app, KeyCode::Enter);
    assert!(
        matches!(&update, Update::Explore(explore::Request::Open(request)) if request.path == Path::new("docs/guide/a.md")),
        "{update:?}"
    );
    named(&mut app, "file_tree");
    press(&mut app, 'G');
    assert!(list(&mut app).contains(&"›  lib/deep/x.rs".to_owned()));
    // Back to the changed files, and a click opens one in the review.
    named(&mut app, "all_files");
    let rows = list(&mut app);
    assert!(!rows.concat().contains("lib/deep"), "{rows:#?}");
    let row = rows
        .iter()
        .position(|row| row.contains("code-07.rs"))
        .unwrap();
    mouse(
        &mut app,
        MouseEventKind::Down(MouseButton::Left),
        5,
        row as u16 + 2,
    );
    assert_eq!((app.focus, app.review.cursor().file), (Pane::Main, 7));
}
