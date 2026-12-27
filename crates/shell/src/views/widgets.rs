//! The panels that open above the smaller islands.
use super::bar::*;
use crate::state::*;
use crate::ui::*;
use smooth_core::agents::{summary as agent_summary, visible_for, Agent, Phase, ServiceStatus, Source};
use smooth_core::config::{Count, Island, Seat};
use smooth_core::date::{Date, DAY};
use smooth_core::i18n::{capital, plural, span, tr, weekday, weekday_short};
use smooth_core::steam::{bar_summary as steam_summary, sorted_chats, Friend, MyStatus, Persona};
use smooth_core::usage::{seats, Plan, Window};
use smooth_core::{rect, Rect};
use smooth_platform::media::{Button, Cmd, Player};
use smooth_platform::wins::Win;

const PAD: f32 = 18.0;
const TOP: usize = 6;
const TRANSPORT: f32 = 44.0;
/// One window among those of an app.
pub const PREVIEW: (f32, f32) = (230.0, 170.0);

pub fn size(st: &State, ctx: Ctx, w: &What) -> (f32, f32) {
    let max = ctx.h - 90.0;
    match w {
        What::Weather => (400.0, 376.0),
        What::Windows(id) => {
            let n = st.windows_on(id, ctx.monitor).len().max(1);
            let cols = n.min(4) as f32;
            let keys = if preview_player(st, id).is_some() { TRANSPORT } else { 0.0 };
            (cols * 236.0 + 20.0, (n.div_ceil(4) as f32 * 176.0 + 20.0 + keys).min(max))
        }
        What::Widget(i) => match i {
            Island::Memory | Island::Cpu => (340.0, PAD * 2.0 + 30.0 + 92.0 + 34.0 + TOP as f32 * 38.0),
            Island::Network => (340.0, PAD * 2.0 + 30.0 + 150.0 + 66.0),
            Island::Disk => (330.0, PAD * 2.0 + 34.0 + st.stats.disks.len().max(1) as f32 * 72.0 + 40.0),
            Island::Ai => (404.0, (PAD * 2.0 + 34.0 + if plans(st).next().is_none() { 210.0 } else { plans_height(st) - 10.0 }).min(max).min(620.0)),
            Island::Agents => {
                let w = if st.agents_compact { 368.0 } else { 416.0 };
                let foot = if t3_available(st) { 44.0 } else { 0.0 };
                let body = (agents_height(st) - 10.0).max(if st.agents_compact { 58.0 } else { 160.0 });
                (w, (PAD * 2.0 + 34.0 + body + foot).min(max).min(640.0))
            }
            Island::Github => (400.0, 260.0),
            Island::Steam => {
                let err = if st.steam.api_error.is_some() { 38.0 } else { 0.0 };
                let chrome = PAD * 2.0 + 30.0 + 42.0 + 40.0 + err + 44.0;
                let body = if !st.steam.installed { 190.0 } else { steam_body_height(st).max(96.0) };
                (396.0, (chrome + body).min(max).min(620.0))
            }
            Island::ScreenTime => (350.0, PAD * 2.0 + 40.0 + 60.0 + 118.0 + 8.0 + 6.0 * 38.0),
            Island::Wallpaper => (440.0, 460.0f32.min(max)),
            Island::Apps => {
                let n = st.tasks_on(ctx.monitor).len().saturating_sub(ctx.apps).max(1);
                (n.min(5) as f32 * 84.0 + 24.0, (n.div_ceil(5) as f32 * 86.0 + 24.0).min(max))
            }
            _ => (300.0, 200.0),
        },
        _ => (300.0, 200.0),
    }
}

/// Whether a widget panel supports pinning open above other windows.
pub fn pinnable(i: Island) -> bool {
    !matches!(i, Island::Apps | Island::Pill | Island::Status | Island::Tray | Island::ShowDesktop)
}

fn pin_button(ui: &mut Ui, r: Rect, island: Island) {
    let pinned = ui.st.pinned.contains(&island);
    let glyph = if pinned { g::UNPIN } else { g::PIN };
    let label = if pinned { tr("Unpin") } else { tr("Keep on top") };
    if pinned {
        ui.p.fill(r, r.h / 2.0, ui.c.accent.alpha(0.18));
        ui.p.icon(glyph, r, 14.0, ui.c.accent);
    } else {
        ui.p.icon(glyph, r, 14.0, ui.c.dim);
    }
    let s = ui.spot(r, label, r.h / 2.0, Act::PinWidget(island));
    s.role = Role::Toggle(pinned);
    s.tip = Some(label.into());
}

fn title(ui: &mut Ui, a: &mut Rect, island: Island, s: &str, right: &str) {
    let pin = rect(a.right() - 26.0, a.y - 3.0, 30.0, 30.0);
    let mut h = a.cut_top(24.0);
    a.cut_top(6.0);
    if pinnable(island) {
        h.cut_right(32.0);
    }
    if !right.is_empty() {
        let w = (ui.p.measure(right, 12.5, 400) + 4.0).min(h.w * 0.58);
        ui.right(right, h.cut_right(w), 12.5, 400, ui.c.dim);
    }
    ui.text(s, h, 15.0, 600, ui.c.text);
    if pinnable(island) {
        pin_button(ui, pin, island);
    }
}

pub fn draw(ui: &mut Ui, w: &What) {
    let (st, c) = (ui.st, ui.c);
    let area = ui.p.area();
    let mut a = area.inset(PAD, PAD);
    let i = match w {
        What::Weather => return weather(ui, a),
        What::Windows(id) => return app_windows(ui, id),
        What::Carried(h) => {
            if let Some(w) = st.wins.iter().find(|w| w.hwnd == *h) {
                preview(ui, w, area, false, None);
            }
            return;
        }
        What::Widget(i) => *i,
        _ => return,
    };
    if pinnable(i) && st.pinned.contains(&i) {
        // Quiet drag affordance centered in the top padding while pinned.
        ui.p.fill(rect(area.cx() - 16.0, 6.0, 32.0, 3.0), 1.5, c.text.alpha(0.18));
    }
    match i {
        Island::Memory => {
            let s = &st.stats;
            let v = if s.mem_total > 0 { s.mem_used as f32 / s.mem_total as f32 } else { 0.0 };
            title(ui, &mut a, i, tr("Memory"), &format!("{} / {}", bytes(s.mem_used), bytes(s.mem_total)));
            big(ui, &mut a, v, tr("in use"));
            top(ui, a, true);
        }
        Island::Cpu => {
            title(ui, &mut a, i, tr("Processor"), "");
            let mut r = a.cut_top(80.0);
            a.cut_top(12.0);
            ui.card(r);
            r = r.inset(14.0, 12.0);
            ui.text(&percent(st.stats.cpu), r.cut_left(86.0), 26.0, 600, c.text);
            let mut h: Vec<f32> = st.cpu.iter().copied().collect();
            while h.len() < 60 {
                h.insert(0, 0.0);
            }
            ui.p.chart(r, &h, 2.0, load_color(&c, st.stats.cpu), true);
            top(ui, a, false);
        }
        Island::Network => {
            title(ui, &mut a, i, tr("Network"), if st.net.name.is_empty() { tr("Not connected") } else { &st.net.name });
            let r = a.cut_top(138.0);
            a.cut_top(12.0);
            ui.card(r);
            let peak = st.traffic.iter().flat_map(|t| [t.0, t.1]).fold(64.0 * 1024.0, f32::max);
            for (k, col) in [(0, c.accent), (1, c.good)] {
                let mut h: Vec<f32> = st.traffic.iter().map(|t| if k == 0 { t.0 } else { t.1 } / peak).collect();
                while h.len() < 60 {
                    h.insert(0, 0.0);
                }
                ui.p.chart(r.inset(12.0, 16.0), &h, 2.0, col, k == 0);
            }
            ui.right(&speed(peak as f64), rect(r.x, r.y + 5.0, r.w - 10.0, 14.0), 10.5, 400, c.faint);
            for (r, (l, v, col)) in a.columns(2, 10.0).into_iter().zip([(tr("Download"), st.stats.down, c.accent), (tr("Upload"), st.stats.up, c.good)]) {
                ui.card(r);
                ui.p.circle(r.x + 17.0, r.y + 21.0, 4.0, col);
                ui.text(l, rect(r.x + 28.0, r.y + 11.0, r.w - 34.0, 18.0), 12.0, 400, c.dim);
                ui.text(&speed(v), rect(r.x + 14.0, r.y + 31.0, r.w - 20.0, 22.0), 15.0, 600, c.text);
            }
        }
        Island::Disk => {
            title(ui, &mut a, i, tr("Disks"), "");
            a.cut_top(4.0);
            for d in &st.stats.disks {
                let r = a.cut_top(72.0).inset(0.0, 4.0);
                ui.card(r);
                let mut q = r.inset(14.0, 11.0);
                let name = if d.label.is_empty() { format!("{} {}:", tr("Disk"), d.letter) } else { format!("{} ({}:)", d.label, d.letter) };
                let mut t = q.cut_top(20.0);
                ui.right(&format!("{} · {}", tr("{} active").replace("{}", &percent(d.busy)), tr("{} free").replace("{}", &bytes(d.free))), t.cut_right(180.0), 12.0, 400, c.dim);
                ui.text(&name, t, 13.0, 600, c.text);
                let b = rect(q.x, q.bottom() - 10.0, q.w, 7.0);
                let v = 1.0 - d.free as f32 / d.total.max(1) as f32;
                ui.p.fill(b, 3.5, c.track);
                ui.p.fill(rect(b.x, b.y, (b.w * v).max(7.0), b.h), 3.5, load_color(&c, v));
                ui.spot(r, &name, 16.0, Act::Url(format!("{}:\\", d.letter)));
            }
            a.cut_top(6.0);
            ui.button(a.cut_top(34.0), None, tr("Free up space"), Kind::Normal, Act::Url("ms-settings:storagesense".into()));
        }
        Island::Ai => limits(ui, a),
        Island::Agents => agents_panel(ui, a),
        Island::Github => github(ui, a),
        Island::Steam => steam_panel(ui, a),
        Island::ScreenTime => screen(ui, a),
        Island::Wallpaper => {
            title(ui, &mut a, i, tr("Wallpaper"), "");
            a.cut_top(4.0);
            let foot = a.cut_bottom(34.0);
            a.cut_bottom(10.0);
            ui.button(foot, None, tr("Personalisation"), Kind::Normal, Act::Url("ms-settings:personalization-background".into()));
            ui.out.body = Some((a, st.wallpapers.len().div_ceil(3) as f32 * 88.0));
        }
        Island::Apps => {
            let tasks = st.tasks_on(ui.ctx.monitor);
            let rest = &tasks[ui.ctx.apps.min(tasks.len())..];
            for (n, t) in rest.iter().enumerate() {
                let r = rect(12.0 + (n % 5) as f32 * 84.0, 12.0 + (n / 5) as f32 * 86.0, 84.0, 86.0).inset(2.0, 2.0);
                let name = st.app_name(&t.id);
                let s = ui.spot(r, &name, 14.0, Act::App(t.id.clone()));
                s.alt = Act::Open(What::Menu(Menu::App(t.id.clone())));
                ui.picture(&IconRef::App(t.id.clone()), rect(r.cx() - 18.0, r.y + 12.0, 36.0, 36.0));
                ui.center(&name, rect(r.x + 4.0, r.bottom() - 26.0, r.w - 8.0, 18.0), 11.5, 400, c.text);
                if !t.windows.is_empty() {
                    let col = if st.alert(t) { c.warn } else { c.accent };
                    ui.p.fill(rect(r.cx() - 3.0, r.y + 51.0, 6.0, 3.0), 1.5, col);
                }
            }
        }
        _ => {}
    }
}

fn big(ui: &mut Ui, a: &mut Rect, v: f32, what: &str) {
    let c = ui.c;
    let r = a.cut_top(80.0);
    a.cut_top(12.0);
    ui.card(r);
    let mut q = r.inset(16.0, 0.0);
    let ring = q.cut_left(56.0);
    ui.p.ring(ring.cx(), ring.cy(), 24.0, 6.0, v, load_color(&c, v), c.track);
    q.cut_left(16.0);
    ui.text(&percent(v), rect(q.x, q.cy() - 25.0, q.w, 32.0), 26.0, 600, c.text);
    ui.text(what, rect(q.x, q.cy() + 7.0, q.w, 18.0), 12.5, 400, c.dim);
}

/// Small loads with a digit after the point, or everything would be 0%.
fn share(v: f32) -> String {
    let p = v * 100.0;
    let s = if p < 9.95 { format!("{p:.1}") } else { format!("{p:.0}") };
    smooth_core::i18n::percent(if smooth_core::i18n::decimal_comma() { s.replace('.', ",") } else { s })
}
fn top(ui: &mut Ui, mut a: Rect, memory: bool) {
    let (st, c) = (ui.st, ui.c);
    ui.text(if memory { tr("Takes the most memory") } else { tr("Works the hardest") }, a.cut_top(28.0), 12.5, 600, c.dim);
    a.cut_top(6.0);
    for p in st.top.iter().take(TOP) {
        let mut r = a.cut_top(38.0);
        ui.picture(&IconRef::App(p.exe.clone()), r.cut_left(26.0).center(24.0, 24.0));
        r.cut_left(10.0);
        ui.right(&if memory { bytes(p.memory) } else { share(p.cpu) }, r.cut_right(74.0), 12.5, 600, c.text);
        ui.text(&st.app_name(&p.exe), r, 13.0, 400, c.text);
    }
}

fn weather(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let Some(w) = &st.weather else { return };
    let town = st.cfg.weather.town.as_ref().map_or("", |t| t.name.as_str());
    let mut h = a.cut_top(64.0);
    ui.p.text(sky_glyph(w.sky, w.day), h.cut_left(60.0), Ui::style(42.0, 400, c.text, smooth_compose::Align::Left));
    h.cut_left(8.0);
    ui.text(&degrees(st, w.temp), h.cut_left(84.0), 38.0, 600, c.text);
    ui.right(town, rect(h.x, h.y + 10.0, h.w, 22.0), 15.0, 600, c.text);
    ui.right(sky_name(w.sky), rect(h.x, h.y + 32.0, h.w, 18.0), 12.5, 400, c.dim);
    a.cut_top(8.0);
    let row = a.cut_top(24.0).columns(3, 4.0);
    for (r, (l, v)) in
        row.into_iter().zip([(tr("Feels like"), degrees(st, w.feels)), (tr("Wind"), format!("{:.0} {}", w.wind, tr("km/h"))), (tr("Humidity"), smooth_core::i18n::percent(w.humidity.round()))])
    {
        let lw = ui.p.measure(l, 12.0, 400) + 5.0;
        ui.text(l, r, 12.0, 400, c.faint);
        ui.text(&v, rect(r.x + lw, r.y, r.w - lw, r.h), 12.0, 600, c.dim);
    }
    a.cut_top(10.0);
    let hours = a.cut_top(92.0);
    ui.card(hours);
    for (r, (h, t, s, rain)) in hours.inset(8.0, 8.0).columns(7, 0.0).into_iter().zip(w.hours.iter().step_by(2)) {
        ui.center(&st.clock(*h as i64 * 60), rect(r.x, r.y, r.w, 16.0), 10.8, 400, c.faint);
        ui.p.text(sky_glyph(*s, (6..21).contains(h)), rect(r.x, r.y + 18.0, r.w, 24.0), Ui::style(17.0, 400, c.text, smooth_compose::Align::Center));
        ui.center(&degrees(st, *t), rect(r.x, r.y + 43.0, r.w, 18.0), 13.0, 600, c.text);
        ui.center(&if *rain >= 10.0 { smooth_core::i18n::percent(rain.round()) } else { String::new() }, rect(r.x, r.y + 61.0, r.w, 14.0), 10.5, 400, c.accent);
    }
    a.cut_top(10.0);
    let (lo, hi) = w.days.iter().take(5).fold((f32::MAX, f32::MIN), |m, d| (m.0.min(d.1), m.1.max(d.2)));
    for (n, (d, l, h, s)) in w.days.iter().take(5).enumerate() {
        let mut r = a.cut_top(27.0);
        let name = if n == 0 { tr("Today").to_string() } else { capital(weekday(d.weekday())) };
        ui.text(&name, r.cut_left(108.0), 13.0, 400, c.text);
        ui.p.text(sky_glyph(*s, true), r.cut_left(34.0), Ui::style(15.0, 400, c.text, smooth_compose::Align::Center));
        ui.right(&degrees(st, *l), r.cut_left(38.0), 12.5, 400, c.dim);
        ui.right(&degrees(st, *h), r.cut_right(36.0), 12.5, 600, c.text);
        let b = rect(r.x + 10.0, r.cy() - 2.5, r.w - 14.0, 5.0);
        let k = (hi - lo).max(1.0);
        ui.p.fill(b, 2.5, c.track);
        ui.p.fill_gradient(rect(b.x + b.w * (l - lo) / k, b.y, (b.w * (h - l) / k).max(5.0), 5.0), 2.5, &[(0.0, c.accent), (1.0, c.warn)], true);
    }
}
fn sky_name(s: smooth_core::feeds::Sky) -> &'static str {
    use smooth_core::feeds::Sky::*;
    match s {
        Clear => tr("Clear"),
        Partly => tr("Partly cloudy"),
        Cloudy => tr("Cloudy"),
        Fog => tr("Fog"),
        Rain => tr("Rain"),
        Snow => tr("Snow"),
        Storm => tr("Storm"),
    }
}

/// What a limit is on, in words.
pub fn window_name(w: &Window) -> String {
    match w.length / DAY {
        _ if !w.label.is_empty() => &w.label,
        _ if w.length == 0 => tr("Limit"),
        0 | 1 => tr("Session"),
        2..=10 => tr("Week"),
        _ => tr("Month"),
    }
    .to_string()
}
/// The accounts of the panel.
fn plans(st: &State) -> impl Iterator<Item = &Plan> {
    st.accounts.iter().zip(seats(&st.cfg.ai, &st.accounts)).filter(|x| x.1 != Seat::Hidden).map(|x| x.0)
}
const HEAD: f32 = 30.0;
const LIMIT: f32 = 44.0;
const LINE: f32 = 20.0;
/// The worst that is about to happen to an account.
fn trouble(p: &Plan, now: i64) -> Option<String> {
    let soon = p.windows.iter().filter(|w| w.used < 99.5).filter_map(|w| Some((w.runs_out(now)?, w)));
    soon.min_by_key(|s| s.0).map(|(s, w)| format!("{}: {}", window_name(w), tr("at this pace runs out in {}").replace("{}", &span(s))))
}
fn plan_height(p: &Plan, now: i64) -> f32 {
    let lines = trouble(p, now).is_some() as u8 + (p.spare > 0) as u8;
    26.0 + HEAD + p.windows.len() as f32 * LIMIT + lines as f32 * LINE + 10.0
}
fn plans_height(st: &State) -> f32 {
    plans(st).map(|p| plan_height(p, utc(st))).sum()
}

fn limits(ui: &mut Ui, mut a: Rect) {
    let st = ui.st;
    let gear = rect(a.right() - 58.0, a.y - 3.0, 30.0, 30.0);
    let what = if st.cfg.ai.count == Count::Left { tr("what is left") } else { tr("what is used") };
    let w = ui.p.measure(tr("AI limits"), 15.0, 600) + 9.0;
    ui.text(what, rect(a.x + w, a.y + 1.0, (a.w - w - 64.0).max(0.0), 24.0), 12.5, 400, ui.c.faint);
    title(ui, &mut a, Island::Ai, tr("AI limits"), "");
    ui.icon_button(gear, g::SETTINGS, tr("Settings"), Act::Open(What::Settings(Page::Ai)));
    a.cut_top(4.0);
    if plans(st).next().is_none() {
        let foot = a.cut_bottom(36.0);
        ui.empty(a, g::BOLT, tr("No numbers yet"), tr("Choose where they should come from"));
        ui.button(foot, None, tr("Choose sources"), Kind::Normal, Act::Open(What::Settings(Page::Ai)));
        return;
    }
    ui.out.body = Some((a, plans_height(st)));
}
fn plan(ui: &mut Ui, r: Rect, p: &Plan) {
    let (st, c, now) = (ui.st, ui.c, utc(ui.st));
    ui.card(r);
    let mut q = r.inset(15.0, 13.0);
    let mut h = q.cut_top(HEAD).inset(0.0, 1.0);
    h.h = 22.0;
    // The program of that service lends its icon, if it is here.
    let app = st.apps.iter().find(|a| a.name.eq_ignore_ascii_case(&p.maker)).or_else(|| st.apps.iter().find(|a| a.name.starts_with(&p.maker)));
    let icon = h.cut_left(22.0);
    match app {
        Some(a) => ui.picture(&IconRef::App(a.id.clone()), icon),
        None => letter(ui.p, &c, &p.maker, icon),
    }
    h.cut_left(9.0);
    if now - p.seen > 1800 {
        let old = tr("Last seen {} ago").replace("{}", &span(now - p.seen));
        let w = ui.p.measure(&old, 11.5, 400) + 4.0;
        ui.right(&old, h.cut_right(w), 11.5, 400, c.faint);
    }
    let w = ui.p.measure(&p.name, 14.0, 600).min(h.w) + 7.0;
    ui.text(&p.name, h.cut_left(w), 14.0, 600, c.text);
    if p.name != p.maker {
        ui.text(&p.maker, h, 12.0, 400, c.faint);
    }
    for w in &p.windows {
        let mut l = q.cut_top(LIMIT);
        let w = w.current(now);
        let v = w.used / 100.0;
        let shown = st.cfg.ai.shown(v);
        let mut t = l.cut_top(20.0);
        ui.right(&percent(shown), t.cut_right(42.0), 13.0, 600, if v > 0.8 { load_color(&c, v) } else { c.text });
        let left = w.resets_at - now;
        let when = match left {
            _ if w.resets_at == 0 => String::new(),
            1.. => tr("resets in {}").replace("{}", &span(left)),
            _ => tr("just reset").into(),
        };
        let long = ui.p.measure(&when, 12.0, 400) + 6.0;
        ui.right(&when, t.cut_right(long), 12.0, 400, c.faint);
        ui.text(&window_name(&w), t, 13.0, 400, c.dim);
        let bar = rect(l.x, l.y + 5.0, l.w, 7.0);
        ui.p.fill(bar, 3.5, load_track(&c, v));
        if shown > 0.0 {
            ui.p.fill(rect(bar.x, bar.y, (bar.w * shown.min(1.0)).max(7.0), 7.0), 3.5, load_color(&c, v));
        }
        // Where an even pace would be by now.
        if let Some(g) = w.gone(now) {
            let x = bar.x + bar.w * st.cfg.ai.shown(g);
            ui.p.fill(rect(x.clamp(bar.x + 1.0, bar.right() - 3.0), bar.y - 2.0, 2.0, 11.0), 1.0, c.text.alpha(0.55));
        }
    }
    if let Some(t) = trouble(p, now) {
        ui.text(&t, q.cut_top(LINE), 12.0, 400, c.warn);
    }
    if p.spare > 0 {
        ui.text(&plural(p.spare as u64, "reset left to use", "resets left to use"), q.cut_top(LINE), 12.0, 400, c.dim);
    }
}

const AGENT_ROW: f32 = 44.0;
const AGENT_ROW_PREVIEW: f32 = 60.0;
const AGENT_MAX_ROWS: usize = 4;

fn t3_available(st: &State) -> bool {
    st.found.t3.is_some()
        || st.t3_mini
        || st.agents.as_ref().is_some_and(|v| v.iter().any(|a| a.is_t3()))
        || st.wins.iter().any(|w| {
            let stem = std::path::Path::new(&w.exe).file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_ascii_lowercase();
            stem.starts_with("t3 code") || stem == "t3"
        })
}

fn agent_row_height(a: &Agent) -> f32 {
    if !a.detail.is_empty() && (a.phase.active() || matches!(a.phase, Phase::Done | Phase::Failed)) {
        AGENT_ROW_PREVIEW
    } else {
        AGENT_ROW
    }
}

fn service_card_height(items: &[&Agent]) -> f32 {
    if items.is_empty() {
        48.0 + 10.0
    } else {
        let rows: f32 = items.iter().take(AGENT_MAX_ROWS).map(|a| agent_row_height(a)).sum();
        22.0 + HEAD + rows + 10.0
    }
}

fn visible_services(st: &State, now: i64) -> Vec<ServiceStatus> {
    let all = st.agents.as_deref().unwrap_or(&[]);
    let mut sum = agent_summary(all, now);
    if st.agents_compact {
        sum.retain(|s| s.phase != Phase::Idle || !visible_for(all, s, now).is_empty());
    }
    sum
}

fn agents_height(st: &State) -> f32 {
    let all = st.agents.as_deref().unwrap_or(&[]);
    let now = utc(st);
    let list = visible_services(st, now);
    if list.is_empty() {
        return 58.0;
    }
    list.iter().map(|s| service_card_height(&visible_for(all, s, now))).sum()
}

fn agents_panel(ui: &mut Ui, mut a: Rect) {
    let (st, c, now) = (ui.st, ui.c, utc(ui.st));
    let all = st.agents.as_deref().unwrap_or(&[]);
    let sum = agent_summary(all, now);
    let waiting: usize = sum.iter().map(|s| s.waiting).sum();
    let working: usize = sum.iter().map(|s| s.working).sum();
    let (status_text, status_col) = if waiting > 0 {
        (plural(waiting as u64, "agent waits for you", "agents wait for you"), c.warn)
    } else if working > 0 {
        (plural(working as u64, "agent at work", "agents at work"), c.accent)
    } else {
        (tr("All quiet").to_string(), c.faint)
    };
    let compact_btn = rect(a.right() - 90.0, a.y - 3.0, 30.0, 30.0);
    let gear = rect(a.right() - 58.0, a.y - 3.0, 30.0, 30.0);
    let w = ui.p.measure(tr("Agents"), 15.0, 600) + 9.0;
    ui.text(&status_text, rect(a.x + w, a.y + 1.0, (a.w - w - 98.0).max(0.0), 24.0), 12.5, 400, status_col);
    title(ui, &mut a, Island::Agents, tr("Agents"), "");
    let compact_label = if st.agents_compact { tr("Show all services") } else { tr("Compact view") };
    if st.agents_compact {
        ui.p.fill(compact_btn, compact_btn.h / 2.0, c.accent.alpha(0.18));
        ui.p.icon(g::EXPAND, compact_btn, 14.0, c.accent);
    } else {
        ui.p.icon(g::COMPACT, compact_btn, 14.0, c.dim);
    }
    let cs = ui.spot(compact_btn, compact_label, compact_btn.h / 2.0, Act::ToggleAgentsCompact);
    cs.role = Role::Toggle(st.agents_compact);
    cs.tip = Some(compact_label.into());
    ui.icon_button(gear, g::SETTINGS, tr("Settings"), Act::Open(What::Settings(Page::Bar)));
    a.cut_top(4.0);
    if t3_available(st) {
        let foot = a.cut_bottom(34.0);
        a.cut_bottom(10.0);
        let cols = foot.columns(2, 8.0);
        ui.button(cols[0], Some(g::WINDOW), tr("Open T3 Code"), Kind::Normal, Act::OpenT3);
        let (mini_glyph, mini_label, mini_kind) = if st.t3_mini { (g::UNPIN, tr("Restore T3"), Kind::Primary) } else { (g::PIN, tr("Compact T3"), Kind::Normal) };
        ui.button(cols[1], Some(mini_glyph), mini_label, mini_kind, Act::ToggleMiniT3);
    }
    ui.out.body = Some((a, agents_height(st)));
}

fn service_card(ui: &mut Ui, r: Rect, s: &ServiceStatus, items: &[&Agent], now: i64) {
    let c = ui.c;
    ui.card(r);
    let mut q = r.inset(14.0, 11.0);
    let mut h = q.cut_top(if items.is_empty() { 26.0 } else { HEAD });
    let col = phase_color(&c, s.phase);
    let dot = h.cut_left(16.0);
    if s.phase.active() {
        ui.p.circle(dot.cx(), dot.cy(), 6.8, col.alpha(0.2));
    }
    ui.p.circle(dot.cx(), dot.cy(), 4.2, col);
    h.cut_left(7.0);
    let state = service_state(s);
    let state_col = match s.phase {
        Phase::Question | Phase::Approval => c.warn,
        Phase::Working => c.accent,
        Phase::Failed => c.bad,
        Phase::Done => c.good,
        Phase::Idle => c.faint,
    };
    let sw = ui.p.measure(&state, 12.0, if s.phase.active() { 600 } else { 400 }).min(h.w * 0.6) + 4.0;
    ui.right(&state, h.cut_right(sw), 12.0, if s.phase.active() { 600 } else { 400 }, state_col);
    let name = if s.label == "Other" { tr("Other") } else { s.label.as_str() };
    ui.text(name, h, 14.0, 600, if items.is_empty() && s.phase == Phase::Idle { c.dim } else { c.text });
    for a in items.iter().take(AGENT_MAX_ROWS) {
        let rh = agent_row_height(a);
        let has_detail = rh > AGENT_ROW;
        let row = q.cut_top(rh).inset(0.0, 2.0);
        let act = match &a.source {
            Source::T3Code => Act::Agent(a.id.clone()),
            Source::Standalone { tool, pid } => Act::FocusAgent { pid: *pid, tool: tool.clone() },
        };
        let label = format!("{}: {}", a.title, doing(a.phase));
        ui.spot(row, &label, 10.0, act);
        let mut inner = row.inset(6.0, 3.0);
        let d = inner.cut_left(14.0);
        ui.p.circle(d.cx(), d.y + 10.0, 3.2, phase_color(&c, a.phase));
        inner.cut_left(4.0);
        let mut top = inner.cut_top(18.0);
        if !a.phase.active() && a.updated_at > 0 && now > a.updated_at {
            let age = tr("{} ago").replace("{}", &span(now - a.updated_at));
            let aw = ui.p.measure(&age, 11.5, 400) + 4.0;
            ui.right(&age, top.cut_right(aw), 11.5, 400, c.faint);
        }
        let title_text = if a.title.is_empty() { a.source_name() } else { a.title.as_str() };
        ui.text(title_text, top, 13.0, if a.phase.active() { 600 } else { 400 }, c.text);
        let sub = [doing(a.phase), a.project.as_str(), a.source_name()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" · ");
        let sub_col = if a.phase.waits() {
            c.warn
        } else if a.phase == Phase::Failed {
            c.bad
        } else {
            c.dim
        };
        if has_detail {
            ui.text(&sub, inner.cut_top(16.0), 11.5, 400, sub_col);
            let detail_col = if a.phase.waits() { c.text } else { c.faint };
            ui.text(&a.detail, inner, 11.5, 400, detail_col);
        } else {
            ui.text(&sub, inner, 11.5, 400, sub_col);
        }
    }
}

fn github(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let user = &st.cfg.feeds.github;
    title(ui, &mut a, Island::Github, "GitHub", user);
    if user.is_empty() || st.github.is_empty() {
        ui.empty(rect(a.x, a.y, a.w, a.h - 46.0), g::CODE, if user.is_empty() { tr("Whose contributions?") } else { tr("Nothing to show yet") }, tr("Enter a user name in settings"));
        ui.button(a.cut_bottom(36.0), None, tr("Open settings"), Kind::Normal, Act::Open(What::Settings(Page::Feeds)));
        return;
    }
    let today = st.today();
    let sum = |n: i64| st.github.iter().filter(|d| d.0 > today.add(-n) && d.0 <= today).map(|d| d.2 as u64).sum::<u64>();
    let row = a.cut_top(56.0).columns(3, 8.0);
    for (r, (l, v)) in row.into_iter().zip([(tr("Today"), sum(1)), (tr("Week"), sum(7)), (tr("Streak"), streak(st, today))]) {
        ui.card(r);
        ui.text(&v.to_string(), rect(r.x + 13.0, r.y + 7.0, r.w - 20.0, 24.0), 18.0, 600, c.text);
        ui.text(l, rect(r.x + 13.0, r.y + 31.0, r.w - 20.0, 16.0), 11.5, 400, c.dim);
    }
    a.cut_top(12.0);
    let weeks = 24;
    let first = today.week_start(st.cfg.general.week_starts_monday).add(-(weeks - 1) * 7);
    let cell = (a.w + 3.0) / weeks as f32;
    for d in &st.github {
        let n = d.0.days() - first.days();
        if n >= 0 && d.0 <= today {
            ui.p.fill(rect(a.x + (n / 7) as f32 * cell, a.y + (n % 7) as f32 * cell, cell - 3.0, cell - 3.0), 3.4, level_color(&c, d.1));
        }
    }
    let area = rect(a.x, a.y, a.w, 7.0 * cell);
    ui.spot(area, tr("Open profile"), 6.0, Act::Url(format!("https://github.com/{user}"))).glow = None;
}
fn streak(st: &State, today: Date) -> u64 {
    let n = |d: Date| st.github.iter().find(|x| x.0 == d).map_or(0, |x| x.2);
    // Today does not break the streak until it is over.
    let start = if n(today) > 0 { 0 } else { 1 };
    (start..400i64).take_while(|i| n(today.add(-i)) > 0).count() as u64
}

const STEAM_SEC: f32 = 24.0;
const STEAM_ROW: f32 = 46.0;
const STEAM_CARD_PAD: f32 = 12.0;

fn steam_section_height(n: usize) -> f32 {
    if n == 0 {
        0.0
    } else {
        STEAM_SEC + STEAM_CARD_PAD + n as f32 * STEAM_ROW + 10.0
    }
}

fn steam_body_height(st: &State) -> f32 {
    let g = sorted_chats(&st.steam, &st.cfg.steam.pinned_chats, st.draft(Field::SteamFilter), st.steam_compact);
    let h = steam_section_height(g.pinned.len()) + steam_section_height(g.open.len()) + steam_section_height(g.rest.len());
    if h == 0.0 {
        120.0
    } else {
        h - 4.0
    }
}

fn persona_color(c: &smooth_core::color::Palette, p: Persona) -> smooth_core::color::Color {
    match p {
        Persona::InGame => c.good,
        Persona::Online | Persona::LookingToPlay | Persona::LookingToTrade => c.accent,
        Persona::Away | Persona::Snooze | Persona::Busy => c.warn,
        Persona::Invisible | Persona::Offline | Persona::Unknown => c.faint,
    }
}

fn persona_text(f: &Friend) -> String {
    match f.persona {
        Persona::InGame if !f.game.is_empty() => tr("Playing {}").replace("{}", &f.game),
        Persona::InGame => tr("In game").into(),
        Persona::Online => tr("Online").into(),
        Persona::LookingToPlay => tr("Looking to play").into(),
        Persona::LookingToTrade => tr("Looking to trade").into(),
        Persona::Busy => tr("Busy").into(),
        Persona::Away => tr("Away").into(),
        Persona::Snooze => tr("Snooze").into(),
        Persona::Invisible => tr("Invisible").into(),
        Persona::Offline => tr("Offline").into(),
        Persona::Unknown => {
            if f.open_tab {
                tr("Open chat").into()
            } else if !f.nickname.is_empty() && !f.name.is_empty() && f.nickname != f.name {
                f.name.clone()
            } else {
                tr("Steam friend").into()
            }
        }
    }
}

fn steam_panel(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let sum = steam_summary(&st.steam, &st.cfg.steam.pinned_chats);
    let (sub_text, sub_col) = if !st.steam.installed {
        (String::new(), c.faint)
    } else if st.steam.has_api_presence {
        if sum.in_game > 0 {
            (format!("{} · {}", tr("{} online").replace("{}", &sum.online.to_string()), tr("{} in game").replace("{}", &sum.in_game.to_string())), c.good)
        } else if sum.online > 0 {
            (tr("{} online").replace("{}", &sum.online.to_string()), c.accent)
        } else {
            (tr("No friends online").into(), c.faint)
        }
    } else if sum.pinned_total > 0 {
        (plural(sum.pinned_total as u64, "pinned chat", "pinned chats"), c.accent)
    } else if sum.open_tabs > 0 {
        (plural(sum.open_tabs as u64, "open chat", "open chats"), c.accent)
    } else {
        (plural(st.steam.friends.len() as u64, "friend", "friends"), c.faint)
    };

    let compact_btn = rect(a.right() - 122.0, a.y - 3.0, 30.0, 30.0);
    let refresh_btn = rect(a.right() - 90.0, a.y - 3.0, 30.0, 30.0);
    let gear_btn = rect(a.right() - 58.0, a.y - 3.0, 30.0, 30.0);
    let pin_btn = rect(a.right() - 26.0, a.y - 3.0, 30.0, 30.0);
    let mut h = a.cut_top(24.0);
    a.cut_top(6.0);
    h.cut_right(126.0);
    let tw = ui.p.measure("Steam", 15.0, 600) + 9.0;
    ui.text("Steam", h.cut_left(tw), 15.0, 600, c.text);
    if !sub_text.is_empty() {
        ui.text(&sub_text, rect(h.x, h.y + 1.0, h.w, h.h), 12.5, 400, sub_col);
    }

    let compact_label = if st.steam_compact { tr("Show all friends") } else { tr("Compact view") };
    if st.steam_compact {
        ui.p.fill(compact_btn, compact_btn.h / 2.0, c.accent.alpha(0.18));
        ui.p.icon(g::EXPAND, compact_btn, 14.0, c.accent);
    } else {
        ui.p.icon(g::COMPACT, compact_btn, 14.0, c.dim);
    }
    let cs = ui.spot(compact_btn, compact_label, compact_btn.h / 2.0, Act::ToggleSteamCompact);
    cs.role = Role::Toggle(st.steam_compact);
    cs.tip = Some(compact_label.into());
    ui.icon_button(refresh_btn, g::REFRESH, tr("Refresh"), Act::RefreshSteam);
    ui.icon_button(gear_btn, g::SETTINGS, tr("Settings"), Act::Open(What::Settings(Page::Feeds)));
    pin_button(ui, pin_btn, Island::Steam);

    if !st.steam.installed {
        let foot = a.cut_bottom(34.0);
        ui.empty(a, g::GAME, tr("Steam not found"), tr("Install Steam or sign in to see your friends"));
        ui.button(foot, Some(g::CHAT), tr("Open Friends"), Kind::Normal, Act::SteamFriends);
        return;
    }

    let search = a.cut_top(34.0);
    a.cut_top(8.0);
    ui.field(search, Field::SteamFilter, tr("Search friends"), Some(g::SEARCH), 13.0);

    // Quick status switcher row (Online / Away / Invisible).
    let status_row = a.cut_top(30.0);
    a.cut_top(10.0);
    let statuses = [(MyStatus::Online, tr("Online"), c.good), (MyStatus::Away, tr("Away"), c.warn), (MyStatus::Invisible, tr("Invisible"), c.faint)];
    for (r, (ms, label, col)) in status_row.columns(3, 6.0).into_iter().zip(statuses) {
        let on = match ms {
            MyStatus::Online => matches!(st.steam.my_status, Persona::Online | Persona::InGame | Persona::LookingToPlay | Persona::LookingToTrade),
            MyStatus::Away => matches!(st.steam.my_status, Persona::Away | Persona::Snooze | Persona::Busy),
            MyStatus::Invisible => matches!(st.steam.my_status, Persona::Invisible | Persona::Offline),
        };
        ui.p.fill(r, 10.0, if on { col.alpha(0.18) } else { c.card });
        if on {
            ui.p.stroke(r, 10.0, 1.0, col.alpha(0.45));
        }
        let mut q = r.inset(10.0, 0.0);
        let dot = q.cut_left(10.0);
        ui.p.circle(dot.cx(), dot.cy(), 3.6, col);
        q.cut_left(5.0);
        ui.text(label, q, 12.0, if on { 600 } else { 400 }, if on { c.text } else { c.dim });
        ui.spot(r, label, 10.0, Act::SteamStatus(ms)).role = Role::Radio(on);
    }

    if let Some(err) = &st.steam.api_error {
        let r = a.cut_top(30.0);
        a.cut_top(8.0);
        ui.p.fill(r, 10.0, c.warn.alpha(0.14));
        ui.text(err, r.inset(10.0, 0.0), 12.0, 400, c.warn);
    }

    let foot = a.cut_bottom(34.0);
    a.cut_bottom(10.0);
    let cols = foot.columns(2, 8.0);
    ui.button(cols[0], Some(g::CHAT), tr("Open Friends"), Kind::Normal, Act::SteamFriends);
    let (mini_glyph, mini_label, mini_kind) = if st.steam_mini { (g::UNPIN, tr("Restore Chat"), Kind::Primary) } else { (g::PIN, tr("Compact Chat"), Kind::Normal) };
    ui.button(cols[1], Some(mini_glyph), mini_label, mini_kind, Act::ToggleMiniSteam);

    ui.out.body = Some((a, steam_body_height(st)));
}

fn steam_section(ui: &mut Ui, a: &mut Rect, heading: &str, items: &[&Friend], pinned: bool) {
    if items.is_empty() {
        return;
    }
    let c = ui.c;
    ui.text(heading, a.cut_top(STEAM_SEC).inset(4.0, 0.0), 12.0, 600, c.dim);
    let card_h = STEAM_CARD_PAD + items.len() as f32 * STEAM_ROW;
    let card = a.cut_top(card_h);
    a.cut_top(10.0);
    ui.card(card);
    let mut inner = card.inset(6.0, STEAM_CARD_PAD / 2.0);
    for f in items {
        let mut row = inner.cut_top(STEAM_ROW);
        let pin_slot = row.cut_right(34.0).center(28.0, 28.0);
        let pin_label = if pinned { tr("Unpin") } else { tr("Pin chat") };
        let pin_glyph = if pinned { g::UNPIN } else { g::PIN };
        ui.p.icon(pin_glyph, pin_slot, 13.0, if pinned { c.accent } else { c.faint });
        let ps = ui.spot(pin_slot, &format!("{pin_label}: {}", f.display_name()), pin_slot.h / 2.0, Act::SteamPin(f.steam_id));
        ps.role = Role::Toggle(pinned);
        ps.tip = Some(pin_label.into());

        let name = f.display_name();
        let sub = persona_text(f);
        ui.spot(row, &format!("{name}: {sub}"), 10.0, Act::SteamChat(f.steam_id));
        let mut q = row.inset(6.0, 5.0);
        let av = q.cut_left(30.0).center(28.0, 28.0);
        if !f.avatar_path.is_empty() {
            let key = format!("{}{}", crate::icons::FACE, f.avatar_path);
            match ui.st.icon(&key) {
                Some(b) => ui.p.image(&b, av, 14.0, 1.0),
                None => letter(ui.p, &c, name, av),
            }
        } else {
            letter(ui.p, &c, name, av);
        }
        let col = persona_color(&c, f.persona);
        ui.p.circle(av.right() - 2.0, av.bottom() - 2.0, 5.2, c.card);
        ui.p.circle(av.right() - 2.0, av.bottom() - 2.0, 3.6, col);
        q.cut_left(10.0);

        let mut top = q.cut_top(19.0);
        if f.open_tab && pinned {
            let tag = tr("Open chat");
            let tw = ui.p.measure(tag, 10.5, 600) + 12.0;
            let pill = top.cut_right(tw).center(tw, 17.0);
            ui.p.fill(pill, 8.5, c.accent.alpha(0.18));
            ui.center(tag, pill, 10.5, 600, c.accent);
            top.cut_right(4.0);
        }
        ui.text(name, top, 13.0, if f.persona.is_online() || f.open_tab { 600 } else { 400 }, c.text);
        let sub_col = match f.persona {
            Persona::InGame => c.good,
            Persona::Online | Persona::LookingToPlay | Persona::LookingToTrade => c.accent,
            Persona::Away | Persona::Snooze | Persona::Busy => c.warn,
            _ if f.open_tab => c.dim,
            _ => c.faint,
        };
        ui.text(&sub, q, 11.5, 400, sub_col);
    }
}

fn screen(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let today = st.today();
    let day = today.add(st.screen_day);
    let mut h = a.cut_top(34.0);
    a.cut_top(6.0);
    pin_button(ui, h.cut_right(30.0).center(28.0, 28.0), Island::ScreenTime);
    if st.screen_day < 0 {
        ui.icon_button(h.cut_right(30.0).center(28.0, 28.0), g::RIGHT, tr("Next day"), Act::ScreenDay(st.screen_day + 1));
    } else {
        h.cut_right(30.0);
    }
    ui.icon_button(h.cut_right(30.0).center(28.0, 28.0), g::LEFT, tr("Previous day"), Act::ScreenDay(st.screen_day - 1));
    let name = match st.screen_day {
        0 => tr("Today").to_string(),
        -1 => tr("Yesterday").to_string(),
        _ => smooth_core::i18n::long_date(day),
    };
    ui.text(tr("Screen time"), h, 15.0, 600, c.text);
    let mut t = a.cut_top(60.0);
    ui.text(&span(st.screen.total(day)), rect(t.x, t.y, t.w, 34.0), 28.0, 600, c.text);
    ui.text(&name, rect(t.x, t.y + 35.0, t.w, 18.0), 12.5, 400, c.dim);
    t = a.cut_top(118.0);
    a.cut_top(8.0);
    let first = day.week_start(st.cfg.general.week_starts_monday);
    let week: Vec<_> = (0..7).map(|i| first.add(i)).collect();
    let max = week.iter().map(|d| st.screen.total(*d)).max().unwrap_or(0).max(3600) as f32;
    for (d, r) in week.into_iter().zip(t.columns(7, 8.0)) {
        let v = st.screen.total(d) as f32 / max;
        let bar = rect(r.x + 4.0, r.y, r.w - 8.0, r.h - 24.0);
        ui.p.fill(bar, 8.0, c.card);
        let q = rect(bar.x, bar.bottom() - (bar.h * v).max(if v > 0.0 { 8.0 } else { 0.0 }), bar.w, (bar.h * v).max(8.0));
        if v > 0.0 {
            ui.p.fill(q, 8.0, if d == day { c.accent } else { c.accent.alpha(0.38) });
        }
        ui.center(
            weekday_short(d.weekday()).trim_end_matches('.'),
            rect(r.x - 4.0, r.bottom() - 19.0, r.w + 8.0, 16.0),
            11.0,
            if d == day { 600 } else { 400 },
            if d == day { c.text } else { c.faint },
        );
        if d <= today {
            ui.spot(r, &format!("{}: {}", weekday(d.weekday()), span(st.screen.total(d))), 9.0, Act::ScreenDay(d.days() - today.days())).role = Role::Radio(d == day);
        }
    }
    let top = st.screen.top(day, 6);
    if top.is_empty() {
        ui.text(tr("Nothing recorded that day"), a.cut_top(38.0), 13.0, 400, c.faint);
    }
    for (id, s) in top {
        let mut r = a.cut_top(38.0);
        ui.picture(&IconRef::App(id.clone()), r.cut_left(26.0).center(24.0, 24.0));
        r.cut_left(10.0);
        ui.right(&span(s), r.cut_right(74.0), 12.5, 600, c.text);
        ui.text(&st.app_name(&id), r, 13.0, 400, c.text);
    }
}

/// A preview represents the whole app. Never guess between two sessions or use the current player as a fallback.
fn preview_player<'a>(st: &'a State, id: &str) -> Option<&'a Player> {
    if !st.cfg.home.media || st.players.is_empty() {
        return None;
    }
    let windows = st.wins.iter().filter_map(|w| Some((st.owner.get(&w.hwnd)?.as_str(), w.aumid.as_str(), w.exe.as_str())));
    let mut matches = st.players.iter().filter(|p| smooth_core::tasks::media_owner(&p.app, windows.clone()) == Some(id));
    let p = matches.next()?;
    (matches.next().is_none() && (p.can_prev || p.can_play_pause || p.can_next)).then_some(p)
}

/// All windows of one app, as live pictures.
fn app_windows(ui: &mut Ui, id: &str) {
    let (st, c) = (ui.st, ui.c);
    let list = st.windows_on(id, ui.ctx.monitor);
    let mut area = ui.p.area();
    let player = preview_player(st, id);
    if let Some(p) = player {
        let keys = area.cut_bottom(TRANSPORT).offset(0.0, -10.0);
        let cmd = |b| Cmd::Preview(p.key, b);
        let toggle = if p.playing { Button::Pause } else { Button::Play };
        super::home::transport_keys(ui, keys, p.playing, p.can_prev.then(|| cmd(Button::Previous)), p.can_play_pause.then(|| cmd(toggle)), p.can_next.then(|| cmd(Button::Next)));
    }
    let rows = list.len().div_ceil(4).max(1);
    let step = ((area.h - 20.0) / rows as f32).min(176.0);
    for (n, w) in list.iter().enumerate() {
        let r = rect(13.0 + (n % 4) as f32 * 236.0, 13.0 + (n / 4) as f32 * step, PREVIEW.0, step - 6.0);
        let on = w.hwnd == st.active;
        if on {
            ui.p.fill(r, 15.0, c.accent.alpha(0.18));
        }
        ui.spot(r, &w.title, 15.0, Act::Window(w.hwnd)).role = Role::Radio(on);
        preview(ui, w, r, true, player);
    }
}
/// The name of a window and what it looks like now. `closes`: with a button for that.
fn preview(ui: &mut Ui, w: &Win, r: Rect, closes: bool, player: Option<&Player>) {
    let mut h = rect(r.x + 10.0, r.y + 4.0, r.w - 14.0, 28.0);
    let x = h.cut_right(26.0);
    if closes {
        ui.icon_button(x.center(24.0, 24.0), g::CLOSE, &format!("{} {}", tr("Close"), w.title), Act::CloseWindow(w.hwnd));
    }
    ui.text(&w.title, h, 12.0, 400, ui.c.text);
    let shot = rect(r.x + 8.0, r.y + 34.0, r.w - 16.0, r.h - 42.0);
    if shot.h <= 0.0 {
        return;
    }
    ui.p.fill(shot, 9.0, ui.c.card);
    if !w.minimized {
        ui.out.thumbs.push((w.hwnd, shot));
    } else if let Some(id) = ui.st.owner.get(&w.hwnd) {
        if let (Some(p), Some(t), Some(cover)) = (player, &ui.st.track, &ui.st.cover) {
            if shot.h > 24.0 && p.app.eq_ignore_ascii_case(&t.app) {
                let side = (shot.h - 16.0).min(104.0);
                let tint = music_color(ui.st);
                ui.p.fill_gradient(shot, 9.0, &[(0.0, tint.alpha(0.26)), (1.0, tint.alpha(0.08))], true);
                ui.p.image(&cover.1, shot.center(side, side), 10.0, 1.0);
                return;
            }
        }
        ui.picture(&IconRef::App(id.clone()), shot.center(40.0, 40.0));
    }
}

pub fn body(ui: &mut Ui, w: &What) {
    let st = ui.st;
    let mut a = ui.p.area();
    if *w == What::Widget(Island::Ai) {
        let all: Vec<_> = plans(st).cloned().collect();
        for p in &all {
            let r = a.cut_top(plan_height(p, utc(st)));
            plan(ui, rect(r.x, r.y, r.w, r.h - 10.0), p);
        }
        return;
    }
    if *w == What::Widget(Island::Agents) {
        let all = st.agents.as_deref().unwrap_or(&[]);
        let now = utc(st);
        let list = visible_services(st, now);
        if list.is_empty() {
            let r = a.cut_top(48.0);
            ui.card(r);
            ui.center(tr("All quiet"), r, 13.0, 400, ui.c.faint);
            return;
        }
        for s in list {
            let items = visible_for(all, &s, now);
            let r = a.cut_top(service_card_height(&items));
            service_card(ui, rect(r.x, r.y, r.w, r.h - 10.0), &s, &items, now);
        }
        return;
    }
    if *w == What::Widget(Island::Steam) {
        let filter = st.draft(Field::SteamFilter);
        let g = sorted_chats(&st.steam, &st.cfg.steam.pinned_chats, filter, st.steam_compact);
        if g.pinned.is_empty() && g.open.is_empty() && g.rest.is_empty() {
            if !filter.trim().is_empty() {
                ui.empty(a, g::SEARCH, tr("Nothing found"), filter);
            } else if st.steam_compact && st.steam.has_api_presence {
                ui.empty(a, g::GAME, tr("No friends online"), tr("Switch off compact view to see offline friends"));
            } else {
                ui.empty(a, g::GAME, tr("No friends yet"), tr("Open Steam Friends to start a chat"));
            }
            return;
        }
        steam_section(ui, &mut a, tr("Pinned chats"), &g.pinned, true);
        steam_section(ui, &mut a, tr("Open chats"), &g.open, false);
        steam_section(ui, &mut a, tr("Friends"), &g.rest, false);
        return;
    }
    if *w != What::Widget(Island::Wallpaper) {
        return;
    }
    for row in st.wallpapers.chunks(3) {
        for (p, r) in row.iter().zip(a.cut_top(88.0).columns(3, 8.0)) {
            let r = rect(r.x, r.y, r.w, r.h - 8.0);
            match st.icon(&format!("wall:{p}")) {
                Some(b) => ui.p.image(&b, r, 12.0, 1.0),
                None => ui.p.fill(r, 12.0, ui.c.card),
            }
            let name = smooth_platform::util::file_stem(p);
            ui.spot(r, &name, 12.0, Act::Wallpaper(p.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn example() -> State {
        let mut st = State::new(Default::default(), smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        st.owner.insert(1, "Player".into());
        st.wins.push(Win { hwnd: 1, title: "Other.exe".into(), aumid: "Player.Id".into(), exe: r"C:\Apps\Player.exe".into(), pid: 1, minimized: false, monitor: 1 });
        for (key, app) in [(1, "Other.exe"), (2, "player.EXE")] {
            st.players.push(Player { key, app: app.into(), playing: key == 1, can_play_pause: true, can_prev: false, can_next: false });
        }
        st
    }

    #[test]
    fn shared_executable_does_not_target_another_profile() {
        let mut st = example();
        st.owner.insert(2, "Work".into());
        st.wins.push(Win { hwnd: 2, aumid: "Work.Id".into(), ..st.wins[0].clone() });
        assert!(preview_player(&st, "Player").is_none());
        assert!(preview_player(&st, "Work").is_none());
        st.players[1].app = "Work.Id".into();
        assert!(preview_player(&st, "Player").is_none());
        assert_eq!(preview_player(&st, "Work").unwrap().key, 2);
    }

    #[test]
    fn preview_targets_the_owner_even_when_paused() {
        let mut st = example();
        assert_eq!(preview_player(&st, "Player").unwrap().key, 2);
        assert!(preview_player(&st, "Unrelated").is_none());
        for name in ["PLAYER.ID", "player", r"C:\Apps\Player.exe"] {
            st.players[1].app = name.into();
            assert_eq!(preview_player(&st, "Player").unwrap().key, 2);
        }
        st.players.pop();
        assert!(preview_player(&st, "Player").is_none());
    }

    #[test]
    fn preview_has_no_controls_for_ambiguous_disabled_or_read_only_sessions() {
        let mut st = example();
        st.players[0].app = "Player.exe".into();
        assert!(preview_player(&st, "Player").is_none());
        st.players.pop();
        st.cfg.home.media = false;
        assert!(preview_player(&st, "Player").is_none());
        st.cfg.home.media = true;
        st.players[0].can_play_pause = false;
        assert!(preview_player(&st, "Player").is_none());
        st.players[0].can_next = true;
        assert!(preview_player(&st, "Player").is_some());
    }

    #[test]
    fn preview_reserves_one_row_per_app_and_respects_screen_height() {
        let mut st = example();
        let mut ctx = Ctx { w: 1366.0, h: 768.0, monitor: 1, apps: 1 };
        let what = What::Windows("Player".into());
        let height = size(&st, ctx, &what).1;
        st.cfg.home.media = false;
        assert_eq!(height, size(&st, ctx, &what).1 + TRANSPORT);
        st.cfg.home.media = true;
        ctx.h = 300.0;
        assert_eq!(size(&st, ctx, &what).1, 210.0);
    }

    #[test]
    fn agents_panel_grows_with_active_services_and_caps_height() {
        let mut st = example();
        let ctx = Ctx { w: 1366.0, h: 768.0, monitor: 1, apps: 1 };
        let idle = size(&st, ctx, &What::Widget(Island::Agents)).1;
        st.agents = Some(vec![Agent {
            id: "a1".into(),
            title: "Build widget".into(),
            project: "smooth".into(),
            detail: String::new(),
            run: "1".into(),
            phase: Phase::Working,
            service: smooth_core::agents::Service::Claude,
            provider: "Claude".into(),
            source: Source::T3Code,
            updated_at: 0,
        }]);
        let busy = size(&st, ctx, &What::Widget(Island::Agents)).1;
        assert!(busy > idle);
        assert!(busy <= 620.0);
    }

    #[test]
    fn steam_panel_grows_with_friends_and_caps_height() {
        let mut st = example();
        st.steam.installed = true;
        st.steam.friends =
            (1..=20).map(|i| Friend { steam_id: smooth_core::steam::account_to_steam64(i), account_id: i, name: format!("Friend {i}"), persona: Persona::Online, ..Default::default() }).collect();
        let ctx = Ctx { w: 1366.0, h: 768.0, monitor: 1, apps: 1 };
        let (w, h) = size(&st, ctx, &What::Widget(Island::Steam));
        assert_eq!(w, 396.0);
        assert!(h <= 620.0);
        assert!(h >= 300.0);
    }
}
