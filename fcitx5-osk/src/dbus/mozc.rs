use std::{collections::HashMap, fmt, time::Duration};

use iced::futures::{SinkExt, Stream};
use zbus::{Connection, Proxy, fdo::DBusProxy, names::BusName, proxy::CacheProperties};
use zvariant::{OwnedObjectPath, OwnedValue, Value};

use super::{
    client::Fcitx5ControllerServiceProxy,
    tray::{ITEM_PATH, StatusNotifierWatcherProxy},
};
use crate::app::Message;

const FCITX: &str = "org.fcitx.Fcitx5";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(2);
const REFRESH_INTERVAL: Duration = Duration::from_millis(750);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MozcMode {
    Direct,
    Hiragana,
    FullKatakana,
    HalfKatakana,
    FullAscii,
    HalfAscii,
}

impl MozcMode {
    fn from_icon(icon: &str) -> Option<Self> {
        let icon = icon.strip_prefix("org.fcitx.Fcitx5.").unwrap_or(icon);
        Some(match icon {
            "fcitx_mozc_direct" => Self::Direct,
            "fcitx_mozc_hiragana" => Self::Hiragana,
            "fcitx_mozc_katakana_full" => Self::FullKatakana,
            "fcitx_mozc_katakana_half" => Self::HalfKatakana,
            "fcitx_mozc_alpha_full" => Self::FullAscii,
            "fcitx_mozc_alpha_half" => Self::HalfAscii,
            _ => return None,
        })
    }
}

impl fmt::Display for MozcMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Direct => "直接入力",
            Self::Hiragana => "ひらがな",
            Self::FullKatakana => "全角カタカナ",
            Self::HalfKatakana => "半角カタカナ",
            Self::FullAscii => "全角英数",
            Self::HalfAscii => "半角英数",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MozcMenu {
    address: MenuAddress,
    pub modes: Vec<MozcMode>,
    pub selected: Option<MozcMode>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct MenuAddress {
    service: zbus::names::OwnedUniqueName,
    path: OwnedObjectPath,
}

async fn find_menu(connection: &Connection) -> zbus::Result<Option<MenuAddress>> {
    let bus = DBusProxy::new(connection).await?;
    let fcitx_pid = bus
        .get_connection_unix_process_id(FCITX.try_into()?)
        .await?;
    let watcher = StatusNotifierWatcherProxy::builder(connection)
        .cache_properties(CacheProperties::No)
        .build()
        .await?;
    for item in watcher.registered_status_notifier_items().await? {
        let (service, path) = item
            .find('/')
            .map_or((item.as_str(), ITEM_PATH), |slash| item.split_at(slash));
        let Ok(name) = BusName::try_from(service) else {
            continue;
        };
        let Ok(owner) = bus.get_name_owner(name).await else {
            continue;
        };
        // Fcitx exports the tray on a separate connection from its controller.
        if bus
            .get_connection_unix_process_id(owner.as_str().try_into()?)
            .await
            .ok()
            != Some(fcitx_pid)
        {
            continue;
        }
        let item = Proxy::new(
            connection,
            owner.as_str(),
            path,
            "org.kde.StatusNotifierItem",
        )
        .await?;
        if item.get_property::<String>("Id").await.ok().as_deref() == Some("Fcitx")
            && let Ok(path) = item.get_property("Menu").await
        {
            return Ok(Some(MenuAddress {
                service: owner,
                path,
            }));
        }
    }
    Ok(None)
}

type Properties = HashMap<String, OwnedValue>;
type Layout = (i32, Properties, Vec<OwnedValue>);

fn string_property<'a>(properties: &'a Properties, name: &str) -> Option<&'a str> {
    properties.get(name)?.try_into().ok()
}

fn property_enabled(properties: &Properties, name: &str) -> bool {
    properties
        .get(name)
        .is_none_or(|value| bool::try_from(value).unwrap_or(false))
}

fn mode_actions(layout: Layout) -> Vec<(MozcMode, i32, bool)> {
    let (_, _, children) = layout;
    let tools = children
        .into_iter()
        .filter_map(|layout| Layout::try_from(layout).ok())
        .find(|(_, properties, _)| {
            matches!(
                string_property(properties, "icon-name"),
                Some("fcitx_mozc_tool" | "org.fcitx.Fcitx5.fcitx_mozc_tool")
            ) && property_enabled(properties, "enabled")
                && property_enabled(properties, "visible")
        });
    let Some((_, _, children)) = tools else {
        return Vec::new();
    };
    children
        .into_iter()
        .filter_map(|layout| Layout::try_from(layout).ok())
        .filter_map(|(id, properties, _)| {
            if string_property(&properties, "toggle-type") != Some("radio")
                || !property_enabled(&properties, "enabled")
                || !property_enabled(&properties, "visible")
            {
                return None;
            }
            let mode = MozcMode::from_icon(string_property(&properties, "icon-name")?)?;
            let checked = properties
                .get("toggle-state")
                .and_then(|v| i32::try_from(v).ok());
            Some((mode, id, checked == Some(1)))
        })
        .collect()
}

impl MenuAddress {
    async fn proxy<'a>(&'a self, connection: &Connection) -> zbus::Result<Proxy<'a>> {
        Proxy::new(
            connection,
            self.service.as_str(),
            self.path.as_str(),
            "com.canonical.dbusmenu",
        )
        .await
    }
}

async fn read_actions(menu: &Proxy<'_>) -> zbus::Result<Vec<(MozcMode, i32, bool)>> {
    let properties = [
        "icon-name",
        "toggle-type",
        "toggle-state",
        "enabled",
        "visible",
    ];
    let (_, layout): (u32, Layout) = menu
        .call("GetLayout", &(0_i32, 2_i32, properties.as_slice()))
        .await?;
    Ok(mode_actions(layout))
}

async fn read_menu(
    connection: &Connection,
    address: &mut Option<MenuAddress>,
) -> zbus::Result<Option<MozcMenu>> {
    if address.is_none() {
        *address = find_menu(connection).await?;
    }
    let Some(address) = address else {
        return Ok(None);
    };
    let actions = read_actions(&address.proxy(connection).await?).await?;
    Ok((!actions.is_empty()).then(|| MozcMenu {
        address: address.clone(),
        modes: actions.iter().map(|(mode, _, _)| *mode).collect(),
        selected: actions
            .iter()
            .find_map(|(mode, _, checked)| checked.then_some(*mode)),
    }))
}

pub fn watch() -> impl Stream<Item = Message> {
    iced::stream::channel(1, async move |mut output| {
        let Ok(connection) = Connection::session().await else {
            return;
        };
        let mut address = None;
        let mut previous = None;
        loop {
            let current =
                match tokio::time::timeout(REQUEST_TIMEOUT, read_menu(&connection, &mut address))
                    .await
                {
                    Ok(Ok(menu)) => menu,
                    _ => {
                        address = None;
                        None
                    }
                };
            if current != previous {
                if output
                    .send(Message::MozcMenuUpdated(current.clone()))
                    .await
                    .is_err()
                {
                    break;
                }
                previous = current;
            }
            tokio::time::sleep(REFRESH_INTERVAL).await;
        }
    })
}

impl MozcMenu {
    pub async fn select(self, mode: MozcMode) -> anyhow::Result<()> {
        tokio::time::timeout(REQUEST_TIMEOUT, async {
            let connection = Connection::session().await?;
            let controller = Fcitx5ControllerServiceProxy::new(&connection).await?;
            if controller.current_input_method().await? != "mozc" {
                return Ok(());
            }
            let menu = self.address.proxy(&connection).await?;
            // Refresh the focused context and resolve the menu ID just before sending the click.
            let _: bool = menu.call("AboutToShow", &(0_i32,)).await?;
            if let Some((_, id, false)) = read_actions(&menu)
                .await?
                .into_iter()
                .find(|(candidate, _, _)| *candidate == mode)
                && controller.current_input_method().await? == "mozc"
            {
                let _: () = menu
                    .call("Event", &(id, "clicked", Value::from(0_i32), 0_u32))
                    .await?;
            }
            Ok::<_, zbus::Error>(())
        })
        .await??;
        Ok(())
    }
}
