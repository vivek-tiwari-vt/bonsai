//! One control model for Iced events and semantic actions.
use crate::{apps::App, read_line};
use accesskit::{Action, Node, Role};
use serde_json::{Value, json};
use std::{
    io::{self, Error, Read, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    time::Duration,
};

pub struct Control {
    pub id: String,
    pub node: Node,
}

impl Control {
    fn new(id: impl Into<String>, label: &str, role: Role) -> Self {
        let mut node = Node::new(role);
        node.set_label(label);
        node.add_action(if matches!(role, Role::TextInput | Role::Label) {
            Action::SetValue
        } else {
            Action::Click
        });
        Self {
            id: id.into(),
            node,
        }
    }

    fn selected(mut self, selected: bool) -> Self {
        self.node.set_selected(selected);
        self
    }

    fn describe(&self) -> Value {
        let actions: &[&str] = match self.node.role() {
            Role::TextInput => &["set_text", "submit"],
            Role::Label => &["set_text"],
            _ => &["click"],
        };
        json!({"node_id": self.id, "role": format!("{:?}", self.node.role()),
            "label": self.node.label(), "value": self.node.value(), "selected": self.node.is_selected(),
            "actions": actions})
    }
}

pub struct Shell {
    pub query: String,
    pub dock: bool,
    pub status: String,
    pub result: String,
    task_request: Value,
    pub windows: Vec<Control>,
    apps: Vec<App>,
    niri: Option<PathBuf>,
    focused: Option<(u64, u32)>,
}

impl Shell {
    pub fn new(apps: Vec<App>, niri: Option<PathBuf>) -> Self {
        Self {
            query: String::new(),
            dock: true,
            status: "Ready".into(),
            result: String::new(),
            task_request: Value::Null,
            windows: Vec::new(),
            apps,
            niri,
            focused: None,
        }
    }

    fn niri(&self, request: Value) -> io::Result<Value> {
        let path = self
            .niri
            .as_ref()
            .ok_or_else(|| Error::other("no Niri compositor"))?;
        let mut socket = UnixStream::connect(path)?;
        socket.set_write_timeout(Some(Duration::from_secs(2)))?;
        writeln!(socket, "{request}")?;
        let response = read_line(&socket, 1024 * 1024)?;
        response
            .get("Ok")
            .cloned()
            .ok_or_else(|| Error::other("Niri rejected the request"))
    }

    pub fn refresh(&mut self) -> io::Result<()> {
        if self.niri.is_none() {
            return Ok(());
        }
        let reply = self.niri(json!("Windows"))?;
        let windows = reply["Windows"]
            .as_array()
            .ok_or_else(|| Error::other("invalid Niri window list"))?;
        self.windows.clear();
        self.focused = None;
        for item in windows {
            let id = item["id"]
                .as_u64()
                .ok_or_else(|| Error::other("missing Niri window ID"))?;
            if item["is_focused"] == true {
                self.focused = item["pid"]
                    .as_u64()
                    .and_then(|pid| u32::try_from(pid).ok())
                    .map(|pid| (id, pid));
            }
            let title = item["title"]
                .as_str()
                .or_else(|| item["app_id"].as_str())
                .unwrap_or("Untitled");
            self.windows.push(
                Control::new(format!("window-{id}"), title, Role::Window)
                    .selected(item["is_focused"] == true),
            );
        }
        Ok(())
    }

    pub fn controls(&self) -> Vec<Control> {
        let mut query = Control::new("search", "Find an app or describe a task", Role::TextInput);
        query.node.set_value(self.query.clone());
        let mut result = Control::new("result", "Workspace result", Role::Label);
        result.node.set_value(self.result.clone());
        let mut controls = vec![
            query,
            Control::new("dock", "Dock", Role::Button).selected(self.dock),
            Control::new("tiles", "Tiles", Role::Button).selected(!self.dock),
            Control::new("clear", "Clear", Role::Button),
            result,
        ];
        let filter = self.query.to_lowercase();
        for (i, app) in self.apps.iter().enumerate() {
            if app.assistant() || app.name.to_lowercase().contains(&filter) {
                controls.push(Control::new(format!("app-{i}"), &app.name, Role::Button));
            }
        }
        controls
    }

    fn tree(&self) -> Value {
        let nodes: Vec<_> = self
            .controls()
            .iter()
            .chain(&self.windows)
            .map(Control::describe)
            .collect();
        json!({"name":"Bonsai", "layout": if self.dock {"dock"} else {"tiles"}, "status":self.status,
            "task_request": self.task_request, "nodes":nodes})
    }

    pub fn act(&mut self, id: &str, action: &str, text: Option<&str>) -> io::Result<()> {
        let controls = self.controls();
        let node = controls
            .iter()
            .chain(&self.windows)
            .find(|n| n.id == id)
            .ok_or_else(|| Error::other("node is not visible"))?;
        match action {
            "set_text" if node.node.supports_action(Action::SetValue) => {
                let text = text.ok_or_else(|| Error::other("missing value"))?;
                if text.len() > 4096
                    || text
                        .chars()
                        .any(|c| c.is_control() && !(id == "result" && matches!(c, '\n' | '\t')))
                {
                    return Err(Error::other(
                        "invalid control character or more than 4096 bytes",
                    ));
                }
                if id == "result" {
                    self.result = text.to_owned();
                    self.status = "Workspace result updated".into();
                } else {
                    self.query = text.to_owned();
                }
            }
            "submit" if id == "search" => {
                let task = self.query.trim();
                if task.is_empty() {
                    return Err(Error::other("enter a task first"));
                }
                // The trusted operator polls the latest request and deduplicates by ID.
                let mut bytes = [0u8; 16];
                std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
                let id = format!("{:032x}", u128::from_be_bytes(bytes));
                self.task_request = json!({"id": id, "task": task});
                self.status = "Task available to the MCP client".into();
            }
            "click" if node.node.supports_action(Action::Click) => match id {
                "clear" => self.query.clear(),
                "dock" | "tiles" => self.dock = id == "dock",
                _ if id.starts_with("app-") => {
                    let index = id[4..].parse::<usize>().map_err(Error::other)?;
                    self.apps[index].launch(&self.query)?;
                    self.status = format!("Started {}", self.apps[index].name);
                }
                _ => {
                    let id = id[7..].parse::<u64>().map_err(Error::other)?;
                    self.niri(json!({"Action":{"FocusWindow":{"id":id}}}))?;
                }
            },
            _ => return Err(Error::other("unsupported action on this node")),
        }
        Ok(())
    }

    pub fn dispatch(&mut self, request: Value) -> io::Result<Value> {
        self.refresh()?;
        match request["name"].as_str() {
            Some("sys.ui.get_tree") => {
                let mut tree = self.tree();
                if request["arguments"]["widgets"] == true {
                    if let Some(node) = crate::widget::read(self.focused)? {
                        tree["nodes"].as_array_mut().unwrap().push(node);
                    }
                }
                Ok(tree)
            }
            Some("sys.ui.act") => {
                let args = &request["arguments"];
                let id = args["node_id"]
                    .as_str()
                    .ok_or_else(|| Error::other("missing node_id"))?;
                let action = args["action"]
                    .as_str()
                    .ok_or_else(|| Error::other("missing action"))?;
                let text = args["value"].as_str().or_else(|| args["text"].as_str());
                if id.starts_with("atspi-") && action == "set_text" {
                    crate::widget::write(self.focused, id, text)?;
                } else {
                    self.act(id, action, text)?;
                }
                Ok(json!({"ok":true,"task_request":self.task_request}))
            }
            _ => Err(Error::other("unknown UI operation")),
        }
    }
}
