use serde_json::Value;
use std::collections::HashSet;

#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct TaskProgress {
    items: Vec<Task>,
    created_calls: HashSet<String>,
    next_id: usize,
    reported_counts: Option<(u32, u32)>,
}

#[derive(Debug, Clone, PartialEq)]
struct Task {
    id: String,
    text: String,
    active: String,
    status: String,
}

impl TaskProgress {
    pub(crate) fn begin_turn(&mut self) {
        self.reported_counts = None;
        if self.items.iter().all(|task| task.status == "completed") {
            self.items.clear();
        }
    }

    pub(crate) fn counts(&self) -> (u32, u32) {
        self.reported_counts.unwrap_or_else(|| {
            let done = self.items.iter().filter(|task| task.status == "completed").count();
            (done as u32, self.items.len() as u32)
        })
    }

    pub(crate) fn set_counts(&mut self, done: u64, total: u64) {
        if let (Ok(done), Ok(total)) = (u32::try_from(done), u32::try_from(total)) {
            self.reported_counts = Some((done.min(total), total));
        }
    }

    pub(crate) fn active_label(&self) -> Option<&str> {
        self.items.iter().find(|task| task.status == "in_progress").and_then(|task| {
            let text = if task.active.is_empty() { &task.text } else { &task.active };
            (!text.is_empty()).then_some(text.as_str())
        })
    }

    pub(crate) fn complete(&mut self, id: &str) {
        if let Some(task) = self.items.iter_mut().find(|task| task.id == id) {
            task.status = "completed".into();
            self.reported_counts = None;
        }
    }

    // The original app receives either a Claude-style tool input or agent-core's Todo change.
    pub(crate) fn apply_tool(&mut self, tool: &str, input: &Value, call_id: Option<&str>, todo: &Value) {
        match todo["change"].as_str() {
            Some("set") => self.replace(&todo["items"], "text", "active"),
            Some("add") => self.add(&todo["item"], "text", "active", call_id),
            Some("update") => self.update(&todo["id"], todo, "text", "active"),
            _ => match tool {
                "TodoWrite" => self.replace(&input["todos"], "content", "activeForm"),
                "update_plan" => self.replace(&input["plan"], "step", "active"),
                "TaskCreate" => self.add(input, "subject", "activeForm", call_id),
                "TaskUpdate" => self.update(&input["taskId"], input, "subject", "activeForm"),
                _ => {}
            },
        }
    }

    fn replace(&mut self, items: &Value, text: &str, active: &str) {
        if let Some(items) = items.as_array() {
            self.items = items.iter().enumerate().map(|(index, item)| {
                Task::read((index + 1).to_string(), item, text, active)
            }).collect();
            self.next_id = self.next_id.max(self.items.len());
            self.reported_counts = None;
        }
    }

    fn add(&mut self, item: &Value, text: &str, active: &str, call_id: Option<&str>) {
        if !item[text].is_string() {
            return;
        }
        if let Some(id) = call_id.filter(|id| !id.is_empty()) {
            if !self.created_calls.insert(id.into()) {
                return;
            }
        }
        self.next_id += 1;
        self.items.push(Task::read(self.next_id.to_string(), item, text, active));
        self.reported_counts = None;
    }

    fn update(&mut self, id: &Value, item: &Value, text: &str, active: &str) {
        let id = match id {
            Value::String(id) => id.clone(),
            Value::Number(id) => id.to_string(),
            _ => return,
        };
        let Some(index) = self.items.iter().position(|task| task.id == id) else { return };
        self.reported_counts = None;
        if item["status"] == "deleted" {
            self.items.remove(index);
            return;
        }
        let task = &mut self.items[index];
        for (key, field) in [("status", &mut task.status), (text, &mut task.text), (active, &mut task.active)] {
            if let Some(value) = item[key].as_str().filter(|value| !value.is_empty()) {
                *field = value.into();
            }
        }
    }
}

impl Task {
    fn read(id: String, item: &Value, text: &str, active: &str) -> Self {
        Self {
            id,
            text: item[text].as_str().unwrap_or("").into(),
            active: item[active].as_str().unwrap_or("").into(),
            status: item["status"].as_str().unwrap_or("pending").into(),
        }
    }
}
