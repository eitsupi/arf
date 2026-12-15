use super::super::conditions::{BufferEmpty, KeyCondition};
use super::super::state::EditorState;
use super::super::{BufferKnownEmpty, CursorAtBegin};
use reedline::{EditCommand, ReedlineEvent};

#[test]
fn test_editor_state_initial() {
    let state = EditorState::new();
    assert_eq!(state.cursor_pos, 0);
    assert_eq!(state.buffer_len, 0);
    assert!(state.cursor_at_begin());
    assert!(state.is_empty());
}

#[test]
fn test_editor_state_move() {
    let mut state = EditorState::new();
    state.buffer_len = 5;
    state.cursor_pos = 2;

    state.update_from_event(&ReedlineEvent::Edit(vec![EditCommand::MoveLeft {
        select: false,
    }]));
    assert_eq!(state.cursor_pos, 1);

    state.update_from_event(&ReedlineEvent::Edit(vec![EditCommand::MoveRight {
        select: false,
    }]));
    assert_eq!(state.cursor_pos, 2);

    state.update_from_event(&ReedlineEvent::Edit(vec![EditCommand::MoveToStart {
        select: false,
    }]));
    assert_eq!(state.cursor_pos, 0);

    state.update_from_event(&ReedlineEvent::Edit(vec![EditCommand::MoveToEnd {
        select: false,
    }]));
    assert_eq!(state.cursor_pos, 5);
}

#[test]
fn test_editor_state_uncertain_on_submit() {
    let mut state = EditorState::new();
    state.buffer = "hello".to_string();
    state.cursor_pos = 5;
    state.buffer_len = 5;
    assert!(!state.uncertain);

    // Submit should mark state as uncertain, not reset it.
    // This is because if validation returns Incomplete, reedline will add
    // a newline without going through parse_event, making our state stale.
    state.update_from_event(&ReedlineEvent::Submit);
    assert!(state.uncertain);

    // Buffer and cursor are preserved (but uncertain, so won't be trusted)
    assert_eq!(state.cursor_pos, 5);
    assert_eq!(state.buffer_len, 5);
}

#[test]
fn test_editor_state_multiple_events() {
    let mut state = EditorState::new();

    // Multiple events in one
    state.update_from_event(&ReedlineEvent::Multiple(vec![
        ReedlineEvent::Edit(vec![EditCommand::InsertChar(':')]),
        ReedlineEvent::Menu("completion_menu".to_string()),
    ]));

    // Only the Edit affects state
    assert_eq!(state.cursor_pos, 1);
    assert_eq!(state.buffer_len, 1);
}

#[test]
fn test_cursor_at_begin_condition() {
    let condition = CursorAtBegin;

    let mut state = EditorState::new();
    assert!(condition.check(&state));

    state.cursor_pos = 1;
    assert!(!condition.check(&state));
}

#[test]
fn test_buffer_empty_condition() {
    let condition = BufferEmpty;

    let mut state = EditorState::new();
    assert!(condition.check(&state));

    state.buffer_len = 1;
    assert!(!condition.check(&state));
}

#[test]
fn test_buffer_known_empty_condition() {
    let condition = BufferKnownEmpty;

    let mut state = EditorState::new();
    state.buffer_len = 0;
    state.uncertain = false;
    assert!(
        condition.check(&state),
        "certain empty buffer should trigger semicolon shortcut condition"
    );

    state.uncertain = true;
    assert!(
        !condition.check(&state),
        "uncertain empty buffer should NOT trigger semicolon shortcut condition"
    );

    state.buffer_len = 1;
    state.uncertain = false;
    assert!(
        !condition.check(&state),
        "non-empty buffer should not match"
    );
}

#[test]
fn test_until_found_right_with_menu_candidate_before_navigation_marks_uncertain() {
    let mut state = EditorState {
        buffer: "hello".to_string(),
        buffer_len: 5,
        cursor_pos: 2,
        uncertain: false,
    };

    state.update_from_event(&ReedlineEvent::UntilFound(vec![
        ReedlineEvent::HistoryHintComplete,
        ReedlineEvent::MenuRight,
        ReedlineEvent::Right,
    ]));

    assert_eq!(state.cursor_pos, 2);
    assert!(state.uncertain);
}

#[test]
fn test_until_found_right_at_buffer_end_marks_state_uncertain() {
    let mut state = EditorState {
        buffer: "hello".to_string(),
        buffer_len: 5,
        cursor_pos: 5,
        uncertain: false,
    };

    state.update_from_event(&ReedlineEvent::UntilFound(vec![
        ReedlineEvent::HistoryHintComplete,
        ReedlineEvent::MenuRight,
        ReedlineEvent::Right,
    ]));

    assert_eq!(state.cursor_pos, 5);
    assert!(state.uncertain);
}

#[test]
fn test_until_found_right_with_empty_buffer_menu_candidate_marks_uncertain() {
    let mut state = EditorState::new();

    state.update_from_event(&ReedlineEvent::UntilFound(vec![
        ReedlineEvent::HistoryHintComplete,
        ReedlineEvent::MenuRight,
        ReedlineEvent::Right,
    ]));

    assert_eq!(state.cursor_pos, 0);
    assert_eq!(state.buffer_len, 0);
    assert!(state.uncertain);
}

#[test]
fn test_until_found_left_with_menu_candidate_marks_uncertain() {
    let mut state = EditorState {
        buffer: "hello".to_string(),
        buffer_len: 5,
        cursor_pos: 2,
        uncertain: false,
    };

    state.update_from_event(&ReedlineEvent::UntilFound(vec![
        ReedlineEvent::MenuLeft,
        ReedlineEvent::Left,
    ]));

    assert_eq!(state.cursor_pos, 2);
    assert!(state.uncertain);
}

#[test]
fn test_until_found_right_without_menu_candidate_tracks_navigation() {
    let mut state = EditorState {
        buffer: "hello".to_string(),
        buffer_len: 5,
        cursor_pos: 2,
        uncertain: false,
    };

    state.update_from_event(&ReedlineEvent::UntilFound(vec![ReedlineEvent::Right]));

    assert_eq!(state.cursor_pos, 3);
    assert!(!state.uncertain);
}

#[test]
fn test_until_found_left_without_menu_candidate_tracks_navigation() {
    let mut state = EditorState {
        buffer: "hello".to_string(),
        buffer_len: 5,
        cursor_pos: 2,
        uncertain: false,
    };

    state.update_from_event(&ReedlineEvent::UntilFound(vec![ReedlineEvent::Left]));

    assert_eq!(state.cursor_pos, 1);
    assert!(!state.uncertain);
}

#[test]
fn test_direct_right_tracks_navigation() {
    let mut state = EditorState {
        buffer: "hello".to_string(),
        buffer_len: 5,
        cursor_pos: 2,
        uncertain: false,
    };

    state.update_from_event(&ReedlineEvent::Right);

    assert_eq!(state.cursor_pos, 3);
    assert!(!state.uncertain);

    state.cursor_pos = state.buffer_len;
    state.update_from_event(&ReedlineEvent::Right);
    assert_eq!(state.cursor_pos, state.buffer_len);
}

#[test]
fn test_direct_left_tracks_navigation() {
    let mut state = EditorState {
        buffer: "hello".to_string(),
        buffer_len: 5,
        cursor_pos: 2,
        uncertain: false,
    };

    state.update_from_event(&ReedlineEvent::Left);

    assert_eq!(state.cursor_pos, 1);
    assert!(!state.uncertain);

    state.cursor_pos = 0;
    state.update_from_event(&ReedlineEvent::Left);
    assert_eq!(state.cursor_pos, 0);
}

fn state_with_cursor(buffer: &str, cursor_pos: usize) -> EditorState {
    EditorState {
        buffer: buffer.to_string(),
        buffer_len: buffer.chars().count(),
        cursor_pos,
        uncertain: false,
    }
}

#[test]
fn test_hint_completion_before_auto_pair_closers_marks_uncertain() {
    let hint_keys = [
        // Right, Ctrl+F, End and Ctrl+E.
        ReedlineEvent::UntilFound(vec![
            ReedlineEvent::HistoryHintComplete,
            ReedlineEvent::MenuRight,
            ReedlineEvent::Right,
        ]),
        ReedlineEvent::UntilFound(vec![
            ReedlineEvent::HistoryHintComplete,
            ReedlineEvent::Edit(vec![EditCommand::MoveToLineEnd { select: false }]),
        ]),
        // Ctrl+Right, Alt+Right and Alt+F.
        ReedlineEvent::UntilFound(vec![
            ReedlineEvent::HistoryHintWordComplete,
            ReedlineEvent::Edit(vec![EditCommand::MoveWordRight { select: false }]),
        ]),
        // Bound on their own.
        ReedlineEvent::HistoryHintComplete,
        ReedlineEvent::HistoryHintWordComplete,
    ];
    for (buffer, cursor) in [(r#"sum(c(1))"#, 7), (r#"paste("ab")"#, 9), (r#"x"#, 1)] {
        for event in &hint_keys {
            let mut state = state_with_cursor(buffer, cursor);
            state.update_from_event(event);
            assert!(state.uncertain, "{buffer} at {cursor}: {event:?}");
        }
    }
}

#[test]
fn test_hint_completion_before_other_text_keeps_tracking() {
    let mut state = state_with_cursor(r#"sum(c(1), x)"#, 7);
    state.update_from_event(&ReedlineEvent::UntilFound(vec![
        ReedlineEvent::HistoryHintComplete,
        ReedlineEvent::MenuRight,
        ReedlineEvent::Right,
    ]));
    assert_eq!(state.cursor_pos, 7);
    assert!(state.uncertain, "MenuRight before Right is ambiguous");

    for event in [
        ReedlineEvent::HistoryHintComplete,
        ReedlineEvent::HistoryHintWordComplete,
    ] {
        let mut state = state_with_cursor(r#"sum(c(1), x)"#, 7);
        state.update_from_event(&event);
        assert!(!state.uncertain, "{event:?}");
    }

    let mut state = state_with_cursor(r#"sum(c(1), x)"#, 7);
    state.update_from_event(&ReedlineEvent::UntilFound(vec![
        ReedlineEvent::HistoryHintComplete,
        ReedlineEvent::Right,
    ]));
    assert_eq!(state.cursor_pos, 8);
    assert!(!state.uncertain);
}
