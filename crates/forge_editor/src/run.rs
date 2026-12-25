//! Запуски: программы игры по шагам из проекта, их вывод и окно внутри редактора.
use forge_core::{lang::{say, tl}, tf};
use crate::state::{Ed, Tab};
use bevy_egui::egui::{self, RichText, ScrollArea, Ui};
use forge_core::project::Profile;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};

pub struct Job {
    pub name: String,
    child: Child,
    pub log: Arc<Mutex<VecDeque<String>>>,
    ready: String,
    pub is_ready: bool,
    pub end: Option<i32>,
}
#[derive(Default)]
pub struct Runner {
    pub profile: Option<Profile>,
    next: usize,
    pub jobs: Vec<Job>,
    os: os::Group,
    window: Option<os::Window>,
    title: String,
    pub look: usize,
}

/// Подстановки в командах: проект переносится на другой компьютер без правок.
pub fn fill(s: &str, root: &std::path::Path) -> String {
    let exe = std::env::current_exe().unwrap_or_default();
    let near = |n: &str| exe.with_file_name(if cfg!(windows) { format!("{n}.exe") } else { n.into() });
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default();
    let net = home.join(".dotnet").join(if cfg!(windows) { "dotnet.exe" } else { "dotnet" });
    let base = if net.exists() { net.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default() } else { std::env::var("DOTNET_ROOT").unwrap_or_default() };
    s.replace("${liveKey}", if s.contains("${liveKey}") { crate::live::own_key() } else { "" }).replace("${dotnetRoot}", &base).replace("${project}", &root.to_string_lossy()).replace("${player}", &near("forge-player").to_string_lossy()).replace("${forge}", &exe.to_string_lossy()).replace("${dotnet}", &if net.exists() { net.to_string_lossy().into_owned() } else { "dotnet".into() })
}

impl Runner {
    pub fn start(&mut self, p: Profile, root: &std::path::Path) -> Result<(), String> {
        self.stop();
        (self.profile, self.next) = (Some(p), 0);
        self.step(root)
    }
    fn step(&mut self, root: &std::path::Path) -> Result<(), String> {
        let Some(s) = self.profile.as_ref().and_then(|p| p.steps.get(self.next)).cloned() else { return Ok(()) };
        self.next += 1;
        let dir = if s.dir.is_empty() { root.to_path_buf() } else { forge_core::project::inside(root, &s.dir)? };
        let cmd = fill(&s.cmd, root);
        let mut c = Command::new(&cmd);
        c.args(s.args.iter().map(|a| fill(a, root))).envs(s.env.iter().map(|(k, v)| (k, fill(v, root)))).current_dir(dir).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        forge_core::git::quiet(&mut c);
        let mut child = c.spawn().map_err(|e| format!("{}: {cmd}: {e}", s.name))?;
        self.os.add(&child);
        let log = Arc::new(Mutex::new(VecDeque::new()));
        for pipe in [child.stdout.take().map(|x| Box::new(x) as Box<dyn std::io::Read + Send>), child.stderr.take().map(|x| Box::new(x) as _)].into_iter().flatten() {
            let log = log.clone();
            std::thread::spawn(move || {
                let mut r = BufReader::new(pipe);
                let mut line = vec![];
                // Не каждая программа пишет в UTF-8: чужие байты не должны рвать чтение.
                while r.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
                    let mut l = log.lock().unwrap();
                    l.push_back(String::from_utf8_lossy(&line).trim_end().to_string());
                    if l.len() > 5000 { l.pop_front(); }
                    line.clear();
                }
            });
        }
        if !s.embed.is_empty() { self.title = s.embed.clone() }
        self.look = self.jobs.len();
        self.jobs.push(Job { name: s.name, child, log, ready: s.ready, is_ready: false, end: None });
        Ok(())
    }
    /// Каждый кадр: кто закончил, кто готов, что запускать дальше.
    pub fn tick(&mut self, root: &std::path::Path) -> Result<Option<String>, String> {
        let mut note = None;
        for j in self.jobs.iter_mut().filter(|j| j.end.is_none()) {
            if let Ok(Some(s)) = j.child.try_wait() { j.end = Some(s.code().unwrap_or(-1)); }
            if !j.is_ready && !j.ready.is_empty() && j.log.lock().unwrap().iter().any(|l| l.contains(&j.ready)) { j.is_ready = true; note = Some(tf!("{}: готово", j.name)) }
        }
        if let Some(j) = self.jobs.last() && self.profile.as_ref().is_some_and(|p| self.next < p.steps.len()) {
            let go = if j.ready.is_empty() { j.end == Some(0) } else { j.is_ready };
            if go { self.step(root)? } else if let Some(c) = j.end && !(j.ready.is_empty() && c == 0) {
                let t = tf!("{}: остановилось, код {c}", j.name);
                self.next = usize::MAX;
                return Err(t);
            }
        }
        if !self.title.is_empty() && self.window.is_none() { self.window = self.os.find(&self.title); if self.window.is_some() { note = Some(tl("Окно игры встроено").into()) } }
        if self.window.as_ref().is_some_and(|w| !w.alive()) { self.window = None; self.title.clear() }
        Ok(note)
    }
    pub fn embedded(&self) -> Option<&str> {
        self.window.as_ref().map(|_| self.title.as_str())
    }
    pub fn waiting(&self) -> bool {
        !self.title.is_empty() && self.window.is_none()
    }
    pub fn place(&mut self, area: Option<[i32; 4]>) {
        if let Some(w) = &mut self.window { w.place(area) }
    }
    pub fn running(&self) -> bool {
        self.jobs.iter().any(|j| j.end.is_none())
    }
    pub fn stop(&mut self) {
        self.window = None;
        self.title.clear();
        self.os.kill();
        for j in &mut self.jobs { let _ = j.child.kill(); let _ = j.child.wait(); }
        self.jobs.clear();
        self.profile = None;
        self.next = 0;
    }
}
impl Drop for Runner {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn start(ed: &mut Ed, name: &str) {
    let Some(p) = ed.ws.project.run.iter().find(|p| p.name == name).cloned() else { return ed.fail(tf!("запуска «{name}» нет")) };
    // Игра должна увидеть последние правки.
    let r = ed.ws.save_all();
    if ed.check(r).is_none() { return }
    let embed = p.steps.iter().any(|s| !s.embed.is_empty());
    let root = ed.ws.root.clone();
    let r = ed.run.start(p, &root);
    if ed.check(r).is_none() { return }
    ed.open(if embed { Tab::Game } else { Tab::Run });
    // Не запрещаем: игра может обойтись и без этого поля. Но о причине человек узнает заранее.
    match ed.ws.validate().as_slice() {
        [] => ed.say(tf!("Запускаю: {name}")),
        [first, more @ ..] => ed.fail(tf!("Запускаю: {name}. В данных есть ошибки ({}): {}. Все: вкладка «Проблемы»", more.len() + 1, first.what)),
    }
}

pub fn panel(ui: &mut Ui, ed: &mut Ed) {
    ui.horizontal_wrapped(|ui| {
        for p in ed.ws.project.run.clone() { if ui.button(say(format!("▶ {}", p.name))).on_hover_text(say(&p.about)).clicked() { start(ed, &p.name) } }
        if ed.run.running() && ui.button(tl("⏹ Остановить")).clicked() { ed.run.stop() }
        if ed.ws.project.run.is_empty() { ui.weak(tl("Способы запуска описывают в настройках проекта, раздел run")); }
    });
    ui.horizontal(|ui| for (i, j) in ed.run.jobs.iter().enumerate() {
        let mark = match j.end { None if j.is_ready || j.ready.is_empty() => "●", None => "…", Some(0) => "✔", Some(_) => "✖" };
        if ui.selectable_label(ed.run.look == i, say(format!("{mark} {}", j.name))).clicked() { ed.run.look = i }
    });
    if let Some(j) = ed.run.jobs.get(ed.run.look) {
        let lines: Vec<String> = j.log.lock().unwrap().iter().cloned().collect();
        ScrollArea::both().auto_shrink(false).stick_to_bottom(true).show_rows(ui, 16.0, lines.len(), |ui, r| for l in &lines[r] { ui.label(RichText::new(say(l)).monospace()); });
        let _ = egui::Id::NULL;
    }
}

#[cfg(windows)]
mod os {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, HWND, LPARAM, RECT};
    use windows_sys::Win32::System::JobObjects::*;
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, GetFocus, SetFocus, VK_LBUTTON};
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    use std::os::windows::io::AsRawHandle;

    /// Группа процессов: закрылся редактор, закрылось и всё, что он запустил.
    pub struct Group(HANDLE);
    unsafe impl Send for Group {}
    unsafe impl Sync for Group {}
    impl Default for Group {
        fn default() -> Self {
            unsafe {
                let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                let mut i: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                i.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                SetInformationJobObject(h, JobObjectExtendedLimitInformation, &i as *const _ as _, size_of_val(&i) as u32);
                Group(h)
            }
        }
    }
    impl Drop for Group {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }
    struct Search {
        job: HANDLE,
        title: String,
        found: HWND,
        mine: u32,
    }
    unsafe extern "system" fn look(h: HWND, p: LPARAM) -> i32 {
        let s = unsafe { &mut *(p as *mut Search) };
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(h, &mut pid);
            if IsWindowVisible(h) == 0 { return 1 }
            if s.mine != 0 { if pid == s.mine && GetWindow(h, GW_OWNER).is_null() { s.found = h; return 0 } return 1 }
            let mut t = [0u16; 256];
            let n = GetWindowTextW(h, t.as_mut_ptr(), 256).max(0) as usize;
            if !String::from_utf16_lossy(&t[..n]).contains(&s.title) { return 1 }
            // Чужое окно с похожим заголовком не трогаем: только процессы, запущенные отсюда.
            let q = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            let mut ours = 0;
            if !q.is_null() { IsProcessInJob(q, s.job, &mut ours); CloseHandle(q); }
            if ours != 0 { s.found = h; return 0 }
        }
        1
    }
    impl Group {
        pub fn add(&self, c: &std::process::Child) {
            unsafe { AssignProcessToJobObject(self.0, c.as_raw_handle() as HANDLE) };
        }
        pub fn kill(&self) {
            unsafe { TerminateJobObject(self.0, 1) };
        }
        pub fn find(&self, title: &str) -> Option<Window> {
            let go = |mine: u32| { let mut s = Search { job: self.0, title: title.into(), found: std::ptr::null_mut(), mine }; unsafe { EnumWindows(Some(look), &mut s as *mut _ as LPARAM) }; s.found };
            let (child, me) = (go(0), go(std::process::id()));
            if child.is_null() || me.is_null() { return None }
            unsafe {
                let s = GetWindowLongW(child, GWL_STYLE) as u32;
                SetWindowLongW(child, GWL_STYLE, ((s & !(WS_POPUP | WS_CAPTION | WS_THICKFRAME | WS_MINIMIZEBOX | WS_MAXIMIZEBOX | WS_SYSMENU)) | WS_CHILD | WS_CLIPSIBLINGS) as i32);
                SetParent(child, me);
                // Без этого редактор закрасит окно игры своим кадром.
                let p = GetWindowLongW(me, GWL_STYLE) as u32;
                SetWindowLongW(me, GWL_STYLE, (p | WS_CLIPCHILDREN) as i32);
                SetFocus(child);
            }
            Some(Window(child as isize, None, me as isize))
        }
    }
    pub struct Window(isize, Option<[i32; 4]>, isize);
    impl Window {
        pub fn alive(&self) -> bool {
            unsafe { IsWindow(self.0 as HWND) != 0 }
        }
        pub fn place(&mut self, a: Option<[i32; 4]>) {
            let h = self.0 as HWND;
            unsafe {
                match a {
                    Some([x, y, w, hh]) => {
                        // Игра могла сама поменять себе размер: сверяем с настоящим.
                        let mut r: RECT = std::mem::zeroed();
                        GetClientRect(h, &mut r);
                        if self.1 != a || (r.right, r.bottom) != (w, hh) { SetWindowPos(h, HWND_TOP, x, y, w, hh, SWP_SHOWWINDOW | SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS); }
                    }
                    None => if self.1.is_some() { ShowWindowAsync(h, SW_HIDE); },
                }
            }
            self.1 = a;
            self.keys(a.is_some());
        }
        /// Клавиатура идёт туда, куда щёлкнули: сама Windows дочернему окну её не отдаёт.
        fn keys(&self, shown: bool) {
            unsafe {
                let (h, me) = (self.0 as HWND, self.2 as HWND);
                if GetForegroundWindow() != me { return }
                if !shown { if GetFocus() != me { SetFocus(me); } return }
                if GetAsyncKeyState(VK_LBUTTON as i32) as u16 & 0x8001 == 0 { return }
                let mut p: POINT = std::mem::zeroed();
                GetCursorPos(&mut p);
                let to = if WindowFromPoint(p) == h { h } else { me };
                if GetFocus() != to { SetFocus(to); }
            }
        }
    }
}
#[cfg(not(windows))]
mod os {
    /// Чужое окно внутрь ставит только Windows: в других системах игра открывается отдельно.
    #[derive(Default)]
    pub struct Group;
    impl Group {
        pub fn add(&self, _: &std::process::Child) {}
        pub fn kill(&self) {}
        pub fn find(&self, _: &str) -> Option<Window> { None }
    }
    pub struct Window;
    impl Window {
        pub fn alive(&self) -> bool { false }
        pub fn place(&mut self, _: Option<[i32; 4]>) {}
    }
}
