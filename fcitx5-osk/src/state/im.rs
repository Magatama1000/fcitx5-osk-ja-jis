use std::{collections::HashMap, rc::Rc, sync::Arc};

use iced::{Font, Task};

use crate::{
    app::{self, Message},
    dbus::{
        client::{InputMethodGroupInfo, InputMethodInfo},
        mozc::MozcMenu,
        server::CandidateAreaState as Fcitx5CandidateAreaState,
    },
    state::KeyboardBackend,
};

pub struct ImState {
    cur_im: Option<String>,
    group_layout: String,
    desktop_layout: Option<String>,
    ims: HashMap<String, Rc<InputMethodInfo>>,
    im_names: Vec<String>,
    candidate_area_state: CandidateAreaState,
    mozc_menu: Option<MozcMenu>,
    keyboard_backend: KeyboardBackend,
}

impl ImState {
    pub fn new(keyboard_backend: KeyboardBackend) -> Self {
        Self {
            cur_im: None,
            group_layout: String::new(),
            desktop_layout: None,
            ims: Default::default(),
            im_names: Default::default(),
            candidate_area_state: Default::default(),
            mozc_menu: None,
            keyboard_backend,
        }
    }

    fn reset_candidate_cursor(&mut self) {
        // I don't know how to reset the candidate state in fcitx5, so I just reset the cursor.
        self.candidate_area_state.reset_cursor();
    }

    pub fn im_names(&self) -> &[String] {
        &self.im_names
    }

    pub fn im_name(&self) -> Option<&String> {
        self.cur_im.as_ref()
    }

    pub fn is_mozc(&self) -> bool {
        self.cur_im.as_deref() == Some("mozc")
    }

    pub fn mozc_menu(&self) -> Option<&MozcMenu> {
        self.mozc_menu.as_ref()
    }

    pub fn set_mozc_menu(&mut self, menu: Option<MozcMenu>) {
        self.mozc_menu = menu;
    }

    pub fn detected_layout(&self) -> Option<&str> {
        let im = self.im_name().map(String::as_str).unwrap_or_default();
        let item_layout = self.ims.get(im).map(|item| item.layout().as_str());
        effective_keyboard_layout(
            im,
            item_layout,
            &self.group_layout,
            self.desktop_layout.as_deref(),
        )
    }

    pub fn update_candidate_area_state(&mut self, state: Arc<Fcitx5CandidateAreaState>) {
        self.candidate_area_state.update(state);
    }

    fn update_ims(&mut self, ims: Vec<InputMethodInfo>) {
        tracing::debug!("New im list: {:?}", ims);
        self.ims = ims
            .into_iter()
            .map(|im| (im.unique_name().clone(), Rc::new(im)))
            .collect();
        self.im_names = self.ims.keys().cloned().collect();
    }

    pub(super) fn update_cur_im(&mut self, unique_name: &str) {
        let cur_im_unique_name = self.im_name().map(|n| n.as_str()).unwrap_or("");

        tracing::debug!(
            "change current im[{}] from im[{}]",
            unique_name,
            cur_im_unique_name
        );

        if unique_name == cur_im_unique_name {
            return;
        }

        self.cur_im = (!unique_name.is_empty()).then(|| unique_name.to_owned());
        self.candidate_area_state.reset();
        self.mozc_menu = None;
    }

    pub fn candidate_area_state(&self) -> &CandidateAreaState {
        &self.candidate_area_state
    }

    fn deactivate(&mut self, im: &str) {
        if self.cur_im.take_if(|i| i == im).is_some() {
            self.candidate_area_state.reset();
            self.mozc_menu = None;
        }
    }

    pub(super) fn on_event(&mut self, event: ImEvent) -> Task<Message> {
        match event {
            ImEvent::UpdateImListAndCurrentIm(group, im) => {
                self.group_layout = group.default_layout().clone();
                self.update_ims(group.into_input_methods());
                self.update_cur_im(&im);
            }
            ImEvent::UpdateCurrentIm(im) => self.update_cur_im(&im),
            ImEvent::DesktopLayoutChanged(layout) => self.desktop_layout = layout,
            ImEvent::SelectIm(im) => return self.select_im(im),
            ImEvent::DeactivateIm(im) => {
                // TODO? other logic
                self.deactivate(&im)
            }
            ImEvent::SyncImList => {
                return self.keyboard_backend.sync_input_methods_and_current_im();
            }
            ImEvent::ResetCandidateCursor => self.reset_candidate_cursor(),
            ImEvent::PrevCandidates => {
                if let Some(page_index) = self.candidate_area_state.prev() {
                    return self.prev_page(page_index);
                }
            }
            ImEvent::NextCandidates(c) => {
                if let Some(page_index) = self.candidate_area_state.next(c) {
                    return self.next_page(page_index);
                }
            }
            ImEvent::SelectCandidate(_) => {}
        }
        Message::nothing()
    }
}

// call fcitx5
impl ImState {
    pub(super) fn update_keyboard_backend(&mut self, keyboard_backend: KeyboardBackend) {
        self.keyboard_backend = keyboard_backend;
    }

    fn select_im(&self, im: String) -> Task<Message> {
        self.keyboard_backend.set_current_im(im).map(|r| match r {
            Ok(_) => Message::Nothing,
            Err(e) => app::error_with_context(e, "select im failed"),
        })
    }

    fn prev_page(&self, page_index: i32) -> Task<Message> {
        self.keyboard_backend
            .prev_page(page_index)
            .map(|r| match r {
                Ok(_) => Message::Nothing,
                Err(e) => app::error_with_context(e, "prev page failed"),
            })
    }

    fn next_page(&self, page_index: i32) -> Task<Message> {
        self.keyboard_backend
            .next_page(page_index)
            .map(|r| match r {
                Ok(_) => Message::Nothing,
                Err(e) => app::error_with_context(e, "next page failed"),
            })
    }
}

fn effective_keyboard_layout<'a>(
    im: &'a str,
    item_layout: Option<&'a str>,
    group_layout: &'a str,
    desktop_layout: Option<&'a str>,
) -> Option<&'a str> {
    let input_layout = item_layout.filter(|layout| !layout.is_empty()).or_else(|| {
        im.strip_prefix("keyboard-")
            .filter(|layout| !layout.is_empty())
    });
    // Fcitx uses its own XKB state only for an IM layout that differs from the group.
    if let Some(layout) = input_layout.filter(|layout| *layout != group_layout) {
        return Some(layout);
    }
    desktop_layout
        .filter(|layout| !layout.is_empty())
        .or_else(|| (!group_layout.is_empty()).then_some(group_layout))
}

#[derive(Default)]
pub struct CandidateAreaState {
    fcitx5_state: Option<Arc<Fcitx5CandidateAreaState>>,
    /// if candidate list is paged in fcitx5
    paged: bool,
    prev_cursors: Vec<usize>,
    cursor: usize,
}

impl CandidateAreaState {
    pub fn update(&mut self, state: Arc<Fcitx5CandidateAreaState>) {
        self.reset_cursor();
        self.paged = false;
        if !state.candidate_text_list().is_empty() {
            if state.has_prev() || state.has_next() {
                self.paged = true;
            }
            self.fcitx5_state = Some(state);
        } else {
            self.fcitx5_state = None;
        }
    }

    /// Be careful, this function should only be called, when the candidate state has been reset in
    /// fcitx5.
    fn reset(&mut self) {
        self.reset_cursor();
        self.fcitx5_state = None;
        self.paged = false;
    }

    pub fn reset_cursor(&mut self) {
        self.cursor = 0;
        self.prev_cursors.clear();
        if self.prev_cursors.capacity() > 16 {
            self.prev_cursors.shrink_to(16);
        }
    }

    pub fn next(&mut self, cursor: usize) -> Option<i32> {
        if let Some(fcitx5_state) = &self.fcitx5_state {
            if cursor > self.cursor && cursor < fcitx5_state.candidate_text_list().len() {
                self.prev_cursors.push(self.cursor);
                self.cursor = cursor;
            } else if cursor >= fcitx5_state.candidate_text_list().len() && fcitx5_state.has_next()
            {
                return Some(fcitx5_state.page_index());
            }
        }
        None
    }

    pub fn prev(&mut self) -> Option<i32> {
        if !self.prev_cursors.is_empty() {
            self.cursor = self.prev_cursors.pop().unwrap_or(0);
        } else if self.cursor != 0 {
            self.cursor = 0;
        } else {
            // check if there is any previous page in fcitx5
            if let Some(fcitx5_state) = &self.fcitx5_state
                && fcitx5_state.has_prev()
            {
                return Some(fcitx5_state.page_index() - 1);
            }
        }
        None
    }

    pub fn has_prev_in_fcitx5(&self) -> bool {
        self.fcitx5_state
            .as_ref()
            .map(|s| s.has_prev())
            .unwrap_or(false)
    }

    pub fn has_next_in_fcitx5(&self) -> bool {
        self.fcitx5_state
            .as_ref()
            .map(|s| s.has_next())
            .unwrap_or(false)
    }

    pub fn is_paged(&self) -> bool {
        self.paged
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    pub fn has_candidate(&self) -> bool {
        self.fcitx5_state.is_some()
    }

    pub fn candidate_list(&self) -> &[Vec<(String, Option<Font>)>] {
        self.fcitx5_state
            .as_ref()
            .map(|s| &s.candidate_text_list()[self.cursor..])
            .unwrap_or_default()
    }
}

#[derive(Clone, Debug)]
pub enum ImEvent {
    SyncImList,
    UpdateImListAndCurrentIm(InputMethodGroupInfo, String),
    DesktopLayoutChanged(Option<String>),
    UpdateCurrentIm(String),
    SelectIm(String),
    DeactivateIm(String),
    ResetCandidateCursor,
    PrevCandidates,
    NextCandidates(usize),
    SelectCandidate(usize),
}

impl From<ImEvent> for Message {
    fn from(value: ImEvent) -> Self {
        Self::ImEvent(value)
    }
}

#[cfg(test)]
mod tests {
    use super::effective_keyboard_layout;

    #[test]
    fn prefers_the_layout_used_by_fcitx() {
        assert_eq!(
            effective_keyboard_layout("mozc", None, "jp", Some("jp")),
            Some("jp")
        );
        assert_eq!(
            effective_keyboard_layout("keyboard-jp", Some(""), "jp", Some("jp")),
            Some("jp")
        );
        assert_eq!(
            effective_keyboard_layout("mozc", Some("us"), "jp", Some("jp")),
            Some("us")
        );
        assert_eq!(
            effective_keyboard_layout("keyboard-us", None, "jp", Some("jp")),
            Some("us")
        );
        assert_eq!(
            effective_keyboard_layout("mozc", Some("jp"), "jp", Some("us")),
            Some("us")
        );
        assert_eq!(
            effective_keyboard_layout("mozc", Some(""), "jp", None),
            Some("jp")
        );
        assert_eq!(effective_keyboard_layout("", None, "", None), None);
    }
}
