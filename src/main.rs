#![windows_subsystem = "windows"]

use eframe::egui;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use windows::core::w;
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, POINT, RECT};
use windows::Win32::Graphics::Gdi::ClientToScreen;
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::{
    AdjustWindowRectEx, EnumWindows, FindWindowW, GetClientRect, GetCursorPos, GetWindowLongPtrW,
    GetWindowRect, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindow, IsWindowVisible,
    SetForegroundWindow, SetWindowLongPtrW, SetWindowPos, ShowWindow, GWL_EXSTYLE, GWL_STYLE,
    HWND_NOTOPMOST, HWND_TOPMOST, SWP_FRAMECHANGED, SW_RESTORE, SW_SHOW, WINDOW_EX_STYLE,
    WINDOW_STYLE, WS_CAPTION, WS_EX_TOPMOST, WS_MAXIMIZEBOX, WS_MINIMIZEBOX, WS_THICKFRAME,
};

const TARGET_PROCESS: &str = "elementclient_64.exe";

#[derive(Clone, Copy, PartialEq, Eq)]
struct FixSettings {
    remove_caption: bool,
    lock_resize: bool,
    move_to_coords: bool,
    target_x: i32,
    target_y: i32,
    always_on_top: bool,
}

impl Default for FixSettings {
    fn default() -> Self {
        Self {
            remove_caption: true,
            lock_resize: true,
            move_to_coords: false,
            target_x: 0,
            target_y: 0,
            always_on_top: false,
        }
    }
}

struct WindowBackup {
    style: isize,
    rect: RECT,
    was_topmost: bool,
}

struct AppState {
    auto_fix: bool,
    settings: FixSettings,
    modified_windows: HashMap<isize, WindowBackup>,
    status_text: String,
    should_exit: bool,
    picking_coords: bool,
}

fn restore_own_window() {
    unsafe {
        if let Ok(hwnd) = FindWindowW(None, w!("PW Borderless Helper")) {
            if !hwnd.0.is_null() {
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }
}

/// Запускает разовый фоновый поток для захвата следующего клика ЛКМ на экране
fn start_coord_picker(state: Arc<Mutex<AppState>>) {
    {
        let mut st = state.lock().unwrap();
        if st.picking_coords {
            return;
        }
        st.picking_coords = true;
        st.status_text = "Кликните ЛКМ в нужное место (ESC — отмена)...".to_string();
    }

    thread::spawn(move || {
        unsafe {
            // 1. Ждем, пока пользователь отпустит ЛКМ после нажатия на кнопку в GUI
            while (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 {
                thread::sleep(Duration::from_millis(15));
            }

            // 2. Ждем нового нажатия ЛКМ или отмены по ESC
            loop {
                if (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0 {
                    let mut st = state.lock().unwrap();
                    st.picking_coords = false;
                    st.status_text = "Выбор координат отменен".to_string();
                    break;
                }

                if (GetAsyncKeyState(VK_LBUTTON.0 as i32) as u16 & 0x8000) != 0 {
                    let mut pt = POINT::default();
                    if GetCursorPos(&mut pt).is_ok() {
                        let mut st = state.lock().unwrap();
                        st.settings.target_x = pt.x;
                        st.settings.target_y = pt.y;
                        st.settings.move_to_coords = true;
                        st.picking_coords = false;
                        st.status_text = format!("Выбраны координаты: X={}, Y={}", pt.x, pt.y);
                    }
                    break;
                }

                thread::sleep(Duration::from_millis(15));
            }
        }
    });
}

fn main() -> eframe::Result<()> {
    let state = Arc::new(Mutex::new(AppState {
        auto_fix: false,
        settings: FixSettings::default(),
        modified_windows: HashMap::new(),
        status_text: "Готов к работе".to_string(),
        should_exit: false,
        picking_coords: false,
    }));

    let bg_state = Arc::clone(&state);
    thread::spawn(move || loop {
        thread::sleep(Duration::from_secs(1));
        let should_run = {
            let mut st = bg_state.lock().unwrap();
            st.modified_windows
                .retain(|&hwnd_val, _| unsafe { IsWindow(HWND(hwnd_val as *mut _)).as_bool() });
            st.auto_fix
        };

        if should_run {
            apply_fix_to_all(&bg_state, true);
        }
    });

    let tray_menu = Menu::new();
    let item_show = MenuItem::new("Открыть окно", true, None);
    let item_auto = CheckMenuItem::new("Исправлять новые окна", true, false, None);
    let item_quit = MenuItem::new("Выход", true, None);

    let show_id = item_show.id().clone();
    let auto_id = item_auto.id().clone();
    let quit_id = item_quit.id().clone();

    let _ = tray_menu.append_items(&[
        &item_show,
        &item_auto,
        &PredefinedMenuItem::separator(),
        &item_quit,
    ]);

    let tray_icon = TrayIconBuilder::new()
        .with_menu(Box::new(tray_menu))
        .with_tooltip("PW Borderless Helper")
        .with_icon(create_tray_icon())
        .build()
        .expect("Не удалось создать иконку в трее");

    TrayIconEvent::set_event_handler(Some(move |event| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
        {
            restore_own_window();
        }
    }));

    let menu_state = Arc::clone(&state);
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| {
        if event.id == show_id {
            restore_own_window();
        } else if event.id == auto_id {
            let mut st = menu_state.lock().unwrap();
            st.auto_fix = !st.auto_fix;
            st.status_text = if st.auto_fix {
                "Авто-режим включен (из трея)".to_string()
            } else {
                "Авто-режим выключен (из трея)".to_string()
            };
        } else if event.id == quit_id {
            std::process::exit(0);
        }
    }));

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([390.0, 335.0])
            .with_resizable(false),
        ..Default::default()
    };

    eframe::run_native(
        "PW Borderless Helper",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_pixels_per_point(1.1);
            Ok(Box::new(PwHelperApp {
                state,
                _tray_icon: tray_icon,
                item_auto,
            }))
        }),
    )
}

struct PwHelperApp {
    state: Arc<Mutex<AppState>>,
    _tray_icon: TrayIcon,
    item_auto: CheckMenuItem,
}

impl PwHelperApp {
    fn hide_to_tray(&self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
    }
}

impl eframe::App for PwHelperApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if ctx.input(|i| i.viewport().close_requested()) {
            let should_exit = self.state.lock().unwrap().should_exit;
            if !should_exit {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.hide_to_tray(ctx);
                return;
            }
        }

        let (current_auto, mut settings, is_picking) = {
            let st = self.state.lock().unwrap();
            (st.auto_fix, st.settings, st.picking_coords)
        };

        if self.item_auto.is_checked() != current_auto {
            self.item_auto.set_checked(current_auto);
        }

        egui::CentralPanel::default().show(ctx, |ui| {
            ui.heading("Perfect World — Фикс окон");
            ui.add_space(6.0);

            let mut auto_fix = current_auto;
            if ui
                .checkbox(&mut auto_fix, "Исправлять новые окна автоматически")
                .changed()
            {
                self.item_auto.set_checked(auto_fix);
                let mut st = self.state.lock().unwrap();
                st.auto_fix = auto_fix;
                st.status_text = if auto_fix {
                    "Авто-режим включен".to_string()
                } else {
                    "Авто-режим выключен".to_string()
                };
            }

            ui.add_space(4.0);
            ui.separator();
            ui.label("Что делать с окном:");

            let mut settings_changed = false;
            settings_changed |= ui
                .checkbox(&mut settings.remove_caption, "Убрать шапку и кнопки управления")
                .changed();
            settings_changed |= ui
                .checkbox(&mut settings.lock_resize, "Запретить изменение размеров мышью")
                .changed();
            settings_changed |= ui
                .checkbox(&mut settings.always_on_top, "Поверх всех окон")
                .changed();
            settings_changed |= ui
                .checkbox(&mut settings.move_to_coords, "Переместить в координаты:")
                .changed();

            // Строка настройки координат X, Y и кнопки выбора кликом
            ui.horizontal(|ui| {
                ui.add_space(20.0);
                ui.label("X:");
                settings_changed |= ui
                    .add(egui::DragValue::new(&mut settings.target_x).speed(1.0))
                    .changed();
                ui.label("Y:");
                settings_changed |= ui
                    .add(egui::DragValue::new(&mut settings.target_y).speed(1.0))
                    .changed();

                let pick_btn_text = if is_picking {
                    "Жду клик..."
                } else {
                    "Указать кликом"
                };

                if ui
                    .add_enabled(!is_picking, egui::Button::new(pick_btn_text))
                    .clicked()
                {
                    start_coord_picker(Arc::clone(&self.state));
                }

                if ui
                    .button("0, 0")
                    .on_hover_text("Сбросить в левый верхний угол")
                    .clicked()
                {
                    settings.target_x = 0;
                    settings.target_y = 0;
                    settings.move_to_coords = true;
                    settings_changed = true;
                }
            });

            if settings_changed {
                self.state.lock().unwrap().settings = settings;
            }

            ui.add_space(10.0);

            ui.columns(2, |cols| {
                if cols[0]
                    .add_sized(
                        [cols[0].available_width(), 24.0],
                        egui::Button::new("Исправить запущенные"),
                    )
                    .clicked()
                {
                    apply_fix_to_all(&self.state, false);
                }

                if cols[1]
                    .add_sized(
                        [cols[1].available_width(), 24.0],
                        egui::Button::new("Отменить исправление"),
                    )
                    .clicked()
                {
                    restore_all_windows(&self.state);
                }
            });

            ui.add_space(6.0);

            ui.columns(2, |cols| {
                if cols[0]
                    .add_sized(
                        [cols[0].available_width(), 24.0],
                        egui::Button::new("Свернуть в трей"),
                    )
                    .clicked()
                {
                    self.hide_to_tray(ctx);
                }

                if cols[1]
                    .add_sized(
                        [cols[1].available_width(), 24.0],
                        egui::Button::new("Выйти полностью"),
                    )
                    .clicked()
                {
                    self.state.lock().unwrap().should_exit = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });

            ui.add_space(8.0);
            ui.separator();

            let (status, count) = {
                let st = self.state.lock().unwrap();
                (st.status_text.clone(), st.modified_windows.len())
            };
            ui.label(format!("Статус: {} (активных окон: {})", status, count));
        });

        if is_picking {
            ctx.request_repaint_after(Duration::from_millis(50));
        } else {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
    }
}

fn create_tray_icon() -> Icon {
    let width = 32u32;
    let height = 32u32;
    let mut rgba = Vec::with_capacity((width * height * 4) as usize);

    for y in 0..height {
        for x in 0..width {
            let is_border = x < 3 || x >= width - 3 || y < 3 || y >= height - 3;
            let is_inner_frame = (x == 6 || x == width - 7) && (y >= 6 && y <= height - 7)
                || (y == 6 || y == height - 7) && (x >= 6 && x <= width - 7);

            if is_border {
                rgba.extend_from_slice(&[20, 90, 180, 255]);
            } else if is_inner_frame {
                rgba.extend_from_slice(&[255, 255, 255, 255]);
            } else {
                rgba.extend_from_slice(&[45, 135, 240, 255]);
            }
        }
    }

    Icon::from_rgba(rgba, width, height).expect("Ошибка генерации иконки")
}

fn get_target_pids() -> HashSet<u32> {
    let mut pids = HashSet::new();
    unsafe {
        if let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };

            if Process32FirstW(snapshot, &mut entry).is_ok() {
                loop {
                    let len = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let exe_name = String::from_utf16_lossy(&entry.szExeFile[..len]);

                    if exe_name.eq_ignore_ascii_case(TARGET_PROCESS) {
                        pids.insert(entry.th32ProcessID);
                    }

                    if Process32NextW(snapshot, &mut entry).is_err() {
                        break;
                    }
                }
            }
            let _ = windows::Win32::Foundation::CloseHandle(snapshot);
        }
    }
    pids
}

struct EnumData {
    pids: HashSet<u32>,
    hwnds: Vec<HWND>,
}

unsafe extern "system" fn enum_windows_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let data = &mut *(lparam.0 as *mut EnumData);
    if IsWindowVisible(hwnd).as_bool() && GetWindowTextLengthW(hwnd) > 0 {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if data.pids.contains(&pid) {
            data.hwnds.push(hwnd);
        }
    }
    BOOL(1)
}

fn find_pw_windows() -> Vec<HWND> {
    let pids = get_target_pids();
    if pids.is_empty() {
        return Vec::new();
    }

    let mut data = EnumData {
        pids,
        hwnds: Vec::new(),
    };

    unsafe {
        let _ = EnumWindows(
            Some(enum_windows_proc),
            LPARAM(&mut data as *mut _ as isize),
        );
    }
    data.hwnds
}

fn apply_fix_to_all(state: &Arc<Mutex<AppState>>, is_auto: bool) {
    let settings = state.lock().unwrap().settings;
    let hwnds = find_pw_windows();
    let mut fixed_now = 0;

    let mut flags_to_remove = 0u32;
    if settings.remove_caption {
        flags_to_remove |= WS_CAPTION.0 | WS_MINIMIZEBOX.0 | WS_MAXIMIZEBOX.0;
    }
    if settings.lock_resize {
        flags_to_remove |= WS_THICKFRAME.0;
    }

    for hwnd in hwnds {
        let hwnd_key = hwnd.0 as isize;
        unsafe {
            let current_style = GetWindowLongPtrW(hwnd, GWL_STYLE);
            let current_ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            let is_already_topmost = (current_ex_style & WS_EX_TOPMOST.0) != 0;

            let mut win_rect = RECT::default();
            if GetWindowRect(hwnd, &mut win_rect).is_err() {
                continue;
            }

            let mut client_rect = RECT::default();
            if GetClientRect(hwnd, &mut client_rect).is_err() {
                continue;
            }
            let mut top_left = POINT { x: 0, y: 0 };
            if !ClientToScreen(hwnd, &mut top_left).as_bool() {
                continue;
            }

            // Целевая позиция левого верхнего угла клиентской области
            let base_x = if settings.move_to_coords {
                settings.target_x
            } else {
                top_left.x
            };
            let base_y = if settings.move_to_coords {
                settings.target_y
            } else {
                top_left.y
            };

            let new_style_u32 = (current_style & !(flags_to_remove as isize)) as u32;
            let mut adjusted = RECT {
                left: base_x,
                top: base_y,
                right: base_x + (client_rect.right - client_rect.left),
                bottom: base_y + (client_rect.bottom - client_rect.top),
            };
            let _ = AdjustWindowRectEx(
                &mut adjusted,
                WINDOW_STYLE(new_style_u32),
                false,
                WINDOW_EX_STYLE(current_ex_style),
            );

            let target_x = adjusted.left;
            let target_y = adjusted.top;
            let target_w = adjusted.right - adjusted.left;
            let target_h = adjusted.bottom - adjusted.top;

            let need_style_change = (current_style & (flags_to_remove as isize)) != 0;
            let need_topmost_change = settings.always_on_top != is_already_topmost;
            let need_move = settings.move_to_coords
                && (win_rect.left != target_x || win_rect.top != target_y);

            if is_auto && !need_style_change && !need_topmost_change && !need_move {
                continue;
            }

            {
                let mut st = state.lock().unwrap();
                st.modified_windows
                    .entry(hwnd_key)
                    .or_insert(WindowBackup {
                        style: current_style,
                        rect: win_rect,
                        was_topmost: is_already_topmost,
                    });
            }

            let new_style = current_style & !(flags_to_remove as isize);
            SetWindowLongPtrW(hwnd, GWL_STYLE, new_style);

            let insert_after = if settings.always_on_top {
                HWND_TOPMOST
            } else {
                HWND_NOTOPMOST
            };

            let _ = SetWindowPos(
                hwnd,
                insert_after,
                target_x,
                target_y,
                target_w,
                target_h,
                SWP_FRAMECHANGED,
            );
            fixed_now += 1;
        }
    }

    if !is_auto || fixed_now > 0 {
        let mut st = state.lock().unwrap();
        st.status_text = if fixed_now > 0 {
            format!("Обновлено окон: {}", fixed_now)
        } else {
            "Подходящих окон не найдено".to_string()
        };
    }
}

fn restore_all_windows(state: &Arc<Mutex<AppState>>) {
    let windows_to_restore: Vec<(isize, WindowBackup)> = {
        let mut st = state.lock().unwrap();
        st.auto_fix = false;
        st.modified_windows.drain().collect()
    };

    let mut restored_count = 0;

    for (hwnd_val, backup) in windows_to_restore {
        let hwnd = HWND(hwnd_val as *mut _);
        unsafe {
            if !IsWindow(hwnd).as_bool() {
                continue;
            }

            SetWindowLongPtrW(hwnd, GWL_STYLE, backup.style);

            let insert_after = if backup.was_topmost {
                HWND_TOPMOST
            } else {
                HWND_NOTOPMOST
            };

            let _ = SetWindowPos(
                hwnd,
                insert_after,
                backup.rect.left,
                backup.rect.top,
                backup.rect.right - backup.rect.left,
                backup.rect.bottom - backup.rect.top,
                SWP_FRAMECHANGED,
            );
            restored_count += 1;
        }
    }

    let mut st = state.lock().unwrap();
    st.status_text = if restored_count > 0 {
        format!("Восстановлено окон: {}", restored_count)
    } else {
        "Нет измененных окон для отката".to_string()
    };
}
