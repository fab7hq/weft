//! Where the keyboard is, and what the person is typing.

use std::collections::HashMap;
use std::path::PathBuf;

use weft_core::steps::Step;

use crate::action::Focus;
use crate::text_field::{Shape, TextField};

/// The message field's file list: the `@` word it is for, by where it
/// starts, the file picked in it, and the word Escape closed it for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FilePick {
    pub at: Option<usize>,
    pub chosen: usize,
    pub closed: Option<usize>,
}

pub struct Typing {
    /// Where the keyboard goes.
    pub focus: Focus,
    /// The button the keyboard is on, under `Focus::Button`, by what it does.
    pub marked: Option<crate::action::Action>,
    /// The tree's search field.
    pub search: TextField,
    /// Each agent's message field, by its project and pane: switching
    /// agents brings each one's draft back. The open Ask's field.
    pub messages: HashMap<(PathBuf, u32), TextField>,
    /// The message field's file list.
    pub file_pick: FilePick,
    /// The person's own words for the Seal's question that takes them.
    pub seal_words: TextField,
}

impl Default for Typing {
    fn default() -> Self {
        Typing {
            focus: Focus::Terminal,
            marked: None,
            search: TextField::new(Shape::Line),
            messages: HashMap::new(),
            file_pick: FilePick::default(),
            seal_words: TextField::new(Shape::Line),
        }
    }
}

/// What Settings holds that is not saved yet.
pub struct SettingsUi {
    /// A setting being typed in Settings, and where it goes: every
    /// project's, or a project's own.
    pub field: TextField,
    pub editing: Option<Vec<String>>,
    /// The setting of days that shows Custom, once picked, whatever its days.
    pub keep_custom: Option<Vec<String>>,
    /// The step Settings shows, and the app its command is for once picked.
    pub step: Step,
    pub step_app: Option<String>,
    /// Each reader's model and effort are open in Settings › Eval.
    pub each_reader: bool,
    /// The tunnel picked in Remote, until it is used.
    pub remote_pick: Option<String>,
}

impl Default for SettingsUi {
    fn default() -> Self {
        SettingsUi {
            field: TextField::new(Shape::Line),
            editing: None,
            keep_custom: None,
            step: Step::Plan,
            step_app: None,
            each_reader: false,
            remote_pick: None,
        }
    }
}
