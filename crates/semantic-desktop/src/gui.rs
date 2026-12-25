use crate::Shared;
use iced::widget::{Column, Row, button, column, container, row, scrollable, text, text_input};
use iced::{Element, Length, Task, Theme};
use std::time::Duration;

#[derive(Clone, Debug)]
enum Message {
    Edit(String),
    Submit,
    Click(String),
    Tick,
}

fn update(state: &mut Shared, event: Message) {
    let mut ui = state.lock().unwrap();
    let outcome = match event {
        Message::Edit(value) => ui.act("search", "set_text", Some(&value)),
        Message::Submit => ui.act("search", "submit", None),
        Message::Click(id) => ui.act(&id, "click", None),
        Message::Tick => ui.refresh(),
    };
    if let Err(e) = outcome {
        ui.status = e.to_string();
    }
}

fn view(state: &Shared) -> Element<'_, Message> {
    let ui = state.lock().unwrap();
    let controls = ui.controls();
    let action = |node: &crate::shell::Control| {
        let label = node.node.label().unwrap_or_default().to_string();
        let style = if node.node.is_selected() == Some(true) {
            button::primary
        } else {
            button::secondary
        };
        button(text(label))
            .padding([9, 16])
            .style(style)
            .on_press(Message::Click(node.id.clone()))
    };
    let header = row![
        text("Bonsai").size(27).width(Length::Fill),
        action(&controls[1]),
        action(&controls[2])
    ]
    .spacing(6)
    .align_y(iced::Center);
    let search = row![
        text_input("Find an app or describe a task", &ui.query)
            .padding(12)
            .on_input(Message::Edit)
            .on_submit(Message::Submit),
        action(&controls[3])
    ]
    .spacing(8)
    .align_y(iced::Center);
    let mut windows = Column::new().spacing(8).push(text("Open windows").size(18));
    if ui.windows.is_empty() {
        windows = windows.push(text("No compositor windows available").size(14));
    }
    for window in &ui.windows {
        windows = windows.push(action(window).width(Length::Fill));
    }
    let mut apps = Row::new().spacing(8);
    for control in &controls[5..] {
        let card = action(control);
        apps = apps.push(if ui.dock {
            card
        } else {
            card.width(165).height(75)
        });
    }
    let mut body = column![
        header,
        search,
        text("Press Enter to send a task to the MCP client").size(13)
    ]
    .spacing(12);
    if !ui.result.is_empty() {
        body = body
            .push(text("Workspace result").size(18))
            .push(scrollable(text(ui.result.clone())).height(95));
    }
    if ui.dock {
        body = body
            .push(scrollable(windows).height(Length::Fill))
            .push(apps.wrap());
    } else {
        body =
            body.push(scrollable(column![apps.wrap(), windows].spacing(20)).height(Length::Fill));
    }
    container(body.push(text(ui.status.clone()).size(14)))
        .padding(24)
        .into()
}

pub fn run(state: Shared) -> iced::Result {
    iced::application("Bonsai", update, view)
        .theme(|_| Theme::TokyoNight)
        .window_size((760.0, 510.0))
        .subscription(|_| iced::time::every(Duration::from_millis(300)).map(|_| Message::Tick))
        .run_with(|| (state, Task::none()))
}
