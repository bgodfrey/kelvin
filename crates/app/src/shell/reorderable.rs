// Port of KiCad 10.0.8 common/dialogs/eda_reorderable_list_dialog.cpp: the lists Available and Enabled of the dialog and the four buttons that move items between them.

pub struct Reorderable {
    pub available: Vec<String>,
    pub enabled: Vec<String>,
    pub selected_available: isize,
    pub selected_enabled: isize,
}

impl Reorderable {
    pub fn new(all_items: &[String], enabled_items: &[String]) -> Reorderable {
        let mut lists = Reorderable { available: all_items.to_vec(), enabled: enabled_items.to_vec(), selected_available: 0, selected_enabled: 0 };
        lists.update_items();
        lists
    }

    pub fn update_items(&mut self) {
        let enabled = &self.enabled;
        self.available.retain(|item| !enabled.contains(item));
    }

    pub fn can_add(&self) -> bool {
        !self.available.is_empty()
    }

    pub fn can_remove(&self) -> bool {
        !self.enabled.is_empty()
    }

    pub fn on_add_item(&mut self) -> bool {
        let Some(at) = index(self.selected_available, self.available.len()) else { return false };
        let item = self.available.remove(at);
        let pos = ((self.selected_enabled + 1).max(0) as usize).min(self.enabled.len());
        self.enabled.insert(pos, item);
        true
    }

    pub fn on_remove_item(&mut self) -> bool {
        let Some(at) = index(self.selected_enabled, self.enabled.len()).filter(|&at| at != 0) else { return false };
        let item = self.enabled.remove(at);
        self.selected_enabled = self.selected_enabled.min(self.enabled.len() as isize - 1);
        let pos = (self.selected_available.max(0) as usize).min(self.available.len());
        self.available.insert(pos, item);
        true
    }

    pub fn on_move_up(&mut self) -> bool {
        let Some(at) = index(self.selected_enabled, self.enabled.len()).filter(|&at| at != 0) else { return false };
        self.enabled.swap(at, at - 1);
        self.selected_enabled -= 1;
        self.update_items();
        true
    }

    pub fn on_move_down(&mut self) -> bool {
        let Some(at) = index(self.selected_enabled, self.enabled.len()).filter(|&at| at + 1 != self.enabled.len()) else { return false };
        self.enabled.swap(at, at + 1);
        self.selected_enabled += 1;
        self.update_items();
        true
    }
}

fn index(selected: isize, len: usize) -> Option<usize> {
    usize::try_from(selected).ok().filter(|&at| at < len)
}
