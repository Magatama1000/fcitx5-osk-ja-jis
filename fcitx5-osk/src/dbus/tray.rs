use iced::futures::{SinkExt, Stream, StreamExt, channel::mpsc};
use zbus::Connection;

use crate::app::Message;

pub(super) const ITEM_PATH: &str = "/StatusNotifierItem";

struct TrayItem {
    activation: mpsc::Sender<Message>,
}

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl TrayItem {
    #[zbus(property)]
    fn category(&self) -> &str {
        "SystemServices"
    }

    #[zbus(property)]
    fn id(&self) -> &str {
        "fcitx5-osk"
    }

    #[zbus(property)]
    fn title(&self) -> &str {
        "On-Screen Keyboard"
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }

    #[zbus(property)]
    fn icon_name(&self) -> &str {
        "input-keyboard"
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    async fn activate(&self, _x: i32, _y: i32) {
        let _ = self.activation.clone().send(Message::ToggleFromTray).await;
    }
}

#[zbus::proxy(
    interface = "org.kde.StatusNotifierWatcher",
    default_service = "org.kde.StatusNotifierWatcher",
    default_path = "/StatusNotifierWatcher"
)]
pub(super) trait StatusNotifierWatcher {
    fn register_status_notifier_item(&self, service: &str) -> zbus::Result<()>;

    #[zbus(property)]
    fn registered_status_notifier_items(&self) -> zbus::Result<Vec<String>>;
}

pub fn watch() -> impl Stream<Item = Message> {
    iced::stream::channel(1, async move |output| {
        if let Err(error) = serve(output).await {
            tracing::warn!("System tray indicator unavailable: {error}");
        }
    })
}

async fn serve(activation: mpsc::Sender<Message>) -> zbus::Result<()> {
    // Plasma removes the item when this subscription drops its connection.
    let connection = Connection::session().await?;
    connection
        .object_server()
        .at(ITEM_PATH, TrayItem { activation })
        .await?;

    let watcher = StatusNotifierWatcherProxy::new(&connection).await?;
    let mut owner_changed = watcher.inner().receive_owner_changed().await?;
    register_item(&watcher).await;
    // The watcher may start after the OSK or restart while the OSK is running.
    while let Some(owner) = owner_changed.next().await {
        if owner.is_some() {
            register_item(&watcher).await;
        }
    }
    Ok(())
}

async fn register_item(watcher: &StatusNotifierWatcherProxy<'_>) {
    if let Err(error) = watcher.register_status_notifier_item(ITEM_PATH).await {
        tracing::debug!("Could not register system tray indicator: {error}");
    }
}
