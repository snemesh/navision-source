// SPDX-License-Identifier: FSL-1.1-ALv2
// Copyright (c) 2026 Sergey Nemesh <snemesh@gmail.com>
//! Settings → Bluetooth: three pages inside the section. The list
//! ([`list`]): the radio, a pairing under way ([`pairing`]), the paired
//! devices and — while the section shows, NovaOS searches — the devices
//! nearby ([`nearby`]). A paired device's page ([`device`]): its address,
//! auto-connect, disconnect and forget, and the headphones' own features.
//! «Дополнительно» ([`more`]): the computer's name and visibility, how
//! devices without a name show, pairing by address, the adapter's reset and
//! whether sound reaches Bluetooth. The words for devices are in [`words`].

mod device;
mod list;
mod more;
mod nearby;
mod pairing;
mod words;

use super::*;
use nova_settings::{BluetoothAction, BluetoothPage};
use nova_system::{Bluetooth, Device, Part};

/// A row's buttons: tint, label, what a click does.
type Buttons<'x> = Vec<(Tint, &'x str, Action)>;

/// Bluetooth in the registry.
pub struct Page;

impl Section for Page {
    fn name(&self) -> &'static str {
        "Bluetooth"
    }
    fn words(&self) -> &'static str {
        "блютуз наушники мышь устройства без имени имя компьютера виден адрес сброс адаптера bluetooth devices"
    }
    fn heading(&self) -> (&'static str, &'static str) {
        ("Bluetooth", "Клавиатуры, мыши, наушники и другие устройства")
    }
    fn icon(&self, a: &Accent) -> (Icon, [Color; 2]) {
        (Icon::Bluetooth, a.sky)
    }
    fn deep(&self) -> &'static [Deep] {
        &DEEP
    }
    #[cfg(test)]
    fn sample(&self) -> SettingsView<'static> {
        static MODEL: std::sync::LazyLock<BluetoothModel> = std::sync::LazyLock::new(BluetoothModel::default);
        BluetoothView { model: &MODEL }.into()
    }
}

/// «Дополнительно»'s rows: the search opens the page.
static DEEP: [Deep; 5] = {
    const MORE: SettingsAction = SettingsAction::Bluetooth(BluetoothAction::Open(BluetoothPage::More));
    [
        Deep { label: "Этот компьютер", go: MORE },
        Deep { label: "Виден другим устройствам", go: MORE },
        Deep { label: "Устройства без имени", go: MORE },
        Deep { label: "Подключить по адресу", go: MORE },
        Deep { label: "Сбросить адаптер Bluetooth", go: MORE },
    ]
};

/// What Bluetooth shows: the page's model, as the compositor made it. Its
/// system controls are the system's ([`Action::System`]), the page's own
/// are [`BluetoothAction`]s.
#[derive(Debug, Clone, Copy)]
pub struct BluetoothView<'a> {
    pub model: &'a BluetoothModel,
}

impl<'a> From<BluetoothView<'a>> for SettingsView<'a> {
    fn from(v: BluetoothView<'a>) -> Self {
        SettingsView::new(section::BLUETOOTH, v)
    }
}

impl<'a> BluetoothView<'a> {
    /// The paired device whose page is open, if it is still paired.
    fn device(&self) -> Option<(&'a Bluetooth, &'a Device)> {
        let BluetoothPage::Device(address) = &self.model.page else { return None };
        let b = self.model.bluetooth.ready()?;
        Some((b, b.devices.iter().find(|d| d.address == *address)?))
    }
}

impl Body for BluetoothView<'_> {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        let b = match &self.model.bluetooth {
            Part::Ready(b) => b,
            Part::Missing => {
                let note = "На этом компьютере нет Bluetooth: нет адаптера или не запущена служба BlueZ";
                c.footnotes(area.x, area.y - row::NOTE.0, area.w, area.y + area.h, &[note], m);
                return;
            }
            Part::Unknown => {
                c.footnotes(area.x, area.y - row::NOTE.0, area.w, area.y + area.h, &["Читаем Bluetooth…"], m);
                return;
            }
        };
        if let Some((b, d)) = self.device() {
            return device::page(c, b, d, area, m);
        }
        match self.model.page {
            BluetoothPage::More => more::page(c, self.model, b, area, m),
            _ => list::page(c, self.model, b, area, m),
        }
    }

    fn subpage(&self) -> Option<Subpage<'_>> {
        subpage(self.model)
    }
}

/// «Bluetooth › Дополнительно», «Bluetooth › AirPods Pro»: the name (and
/// «‹») goes back to the list.
fn subpage(model: &BluetoothModel) -> Option<Subpage<'_>> {
    let up = Action::from(BluetoothAction::Open(BluetoothPage::List));
    if let Some((_, d)) = (BluetoothView { model }).device() {
        let lead = if d.headset.is_some() { "Наушники: шум, разговор и микрофон" } else { words::kind_name(d.kind) };
        return Some(Subpage { title: &d.name, lead, up });
    }
    (model.page == BluetoothPage::More && model.bluetooth.ready().is_some())
        .then_some(Subpage { title: "Дополнительно", lead: "Имя и видимость компьютера, поиск, сброс адаптера", up })
}

impl Body for BluetoothModel {
    fn draw(&self, c: &mut Ctx, area: RectF, m: &mut dyn Measure) {
        BluetoothView { model: self }.draw(c, area, m)
    }
    fn subpage(&self) -> Option<Subpage<'_>> {
        subpage(self)
    }
}

impl PageAction for BluetoothAction {
    fn access(&self, _: bool) -> Option<AccessRow> {
        match self {
            BluetoothAction::Open(BluetoothPage::List) => drawn(Role::Button, "Bluetooth"),
            BluetoothAction::Open(BluetoothPage::More) => drawn(Role::Button, "Дополнительно"),
            BluetoothAction::Open(BluetoothPage::Device(_)) => drawn(Role::Button, "Устройство"),
            BluetoothAction::Filter(_) | BluetoothAction::Unnamed(_) => drawn(Role::Radio, "Вариант"),
            BluetoothAction::NearFirst(_) => fixed(Role::Switch, "Сначала ближние"),
            BluetoothAction::More(_) => drawn(Role::Button, "Показать"),
            BluetoothAction::SaveName => drawn(Role::Button, "Сохранить"),
            BluetoothAction::PairAddress => drawn(Role::Button, "Подключить"),
        }
    }
    /// Segments: a ghost of the plate where it would move.
    fn highlights(&self) -> bool {
        matches!(self, BluetoothAction::Filter(_) | BluetoothAction::Unnamed(_) | BluetoothAction::More(_) | BluetoothAction::Open(_))
    }
}

/// A device's row: its kind's icon, its label, the line under it, buttons
/// at the right; `open` makes the whole row lead to the device's page,
/// with «›» after the buttons.
#[allow(clippy::too_many_arguments)] // a drawing step: the frame, the group, which row and device, its words, buttons, link and the measure
fn device_row(c: &mut Ctx, g: &mut Group, id: &str, d: &Device, sub: &str, buttons: Buttons, open: Option<Action>, m: &mut dyn Measure) {
    let size = Size::S;
    let label = d.label();
    let icon = (device_icon(d.kind), words::kind_colors(c, d.kind));
    if buttons.is_empty() {
        let trail = open.map_or(Trail::None, Trail::Link);
        g.row(c, Row::new(id, &label, sub, trail).icon(icon.0, icon.1), m);
        return;
    }
    let chevron = if open.is_some() { LINK_ROOM } else { 0.0 };
    let room = buttons.iter().map(|(_, l, _)| c.button_width(size, l, m)).sum::<f32>() + button::ROW_GAP * (buttons.len() - 1) as f32;
    let placed = g.row(c, Row::new(id, &label, sub, Trail::Space(room + chevron, size.height())).icon(icon.0, icon.1), m);
    let right = placed.control.x + placed.control.w - chevron;
    if let Some(open) = open {
        let ch = RectF::new(right + chevron - LINK, placed.rect.y + (placed.rect.h - LINK) / 2.0, LINK, LINK);
        c.icon(ch, Icon::ChevronRight, c.text2());
        // Before the buttons: the later a place, the higher, so they keep their own presses.
        c.hits.push(Hit { rect: placed.rect, action: open });
    }
    c.row_buttons(&format!("{id}-btn"), &label, right, placed.control.y, size, &buttons, m);
}

/// «›» after a row's buttons, and the room it takes there.
const LINK: f32 = 16.0;
const LINK_ROOM: f32 = LINK + 10.0;

use nova_paint::button;

#[cfg(test)]
mod tests;
