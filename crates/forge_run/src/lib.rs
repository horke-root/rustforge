//! Запуски: программы игры по шагам из проекта, их вывод и окно внутри редактора. Без Bevy и окон: `forge-run` собирается за секунды.
use forge_core::{lang::{say, tl}, tf};
use forge_core::project::{Profile, Step};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};

/// Сколько ждать программу, которая сохраняет своё.
const PATIENCE: Duration = Duration::from_secs(15);

pub struct Job {
    pub name: String,
    child: Child,
    pub log: Arc<Mutex<VecDeque<String>>>,
    pub ready: String,
    leash: bool,
    pub is_ready: bool,
    pub end: Option<i32>,
}
#[derive(Default)]
pub struct Runner {
    pub profile: Option<Profile>,
    /// Значения, которые дал тот, кто запускает: подставляются вместо ${имя} только в аргументы.
    vars: Vec<(String, String)>,
    next: usize,
    /// Первая программа последнего шага: у шага с copies их несколько.
    first: usize,
    pub jobs: Vec<Job>,
    os: os::Group,
    window: Option<os::Window>,
    title: String,
    pub look: usize,
    /// Вывод программ ещё и в консоль: запуск без редактора.
    echo: bool,
}

/// Ключ для серверов, которые поднимаем сами. Живёт, пока открыта программа, и нигде не сохраняется.
pub fn own_key() -> &'static str {
    static KEY: OnceLock<String> = OnceLock::new();
    KEY.get_or_init(forge_live::secret)
}

/// Подстановки в командах: проект переносится на другой компьютер без правок.
pub fn fill(s: &str, root: &std::path::Path) -> String {
    let exe = std::env::current_exe().unwrap_or_default();
    let near = |n: &str| exe.with_file_name(if cfg!(windows) { format!("{n}.exe") } else { n.into() });
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default();
    let net = home.join(".dotnet").join(if cfg!(windows) { "dotnet.exe" } else { "dotnet" });
    let base = if net.exists() { net.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default() } else { std::env::var("DOTNET_ROOT").unwrap_or_default() };
    s.replace("${liveKey}", if s.contains("${liveKey}") { own_key() } else { "" }).replace("${dotnetRoot}", &base).replace("${project}", &root.to_string_lossy()).replace("${player}", &near("forge-player").to_string_lossy()).replace("${forge}", &near("forge").to_string_lossy()).replace("${dotnet}", &if net.exists() { net.to_string_lossy().into_owned() } else { "dotnet".into() })
}

impl Runner {
    pub fn start(&mut self, p: Profile, vars: Vec<(String, String)>, root: &std::path::Path) -> Result<(), String> {
        self.stop();
        self.vars = vars;
        // Чего не дали, то берём из проекта.
        for (k, v) in &p.vars { if !self.vars.iter().any(|x| x.0 == *k) { self.vars.push((k.clone(), v.clone())) } }
        (self.profile, self.next) = (Some(p), 0);
        self.step(root)
    }
    fn step(&mut self, root: &std::path::Path) -> Result<(), String> {
        let Some(s) = self.profile.as_ref().and_then(|p| p.steps.get(self.next)).cloned() else { return Ok(()) };
        self.next += 1;
        let each = s.each(&self.vars)?;
        self.first = self.jobs.len();
        for (i, args) in each.iter().enumerate() {
            let name = if each.len() > 1 { format!("{} {}", s.name, i + 1) } else { s.name.clone() };
            self.launch(&s, name, args, root)?;
        }
        if !s.embed.is_empty() { self.title = s.embed }
        Ok(())
    }
    fn launch(&mut self, s: &Step, name: String, args: &[String], root: &std::path::Path) -> Result<(), String> {
        let dir = if s.dir.is_empty() { root.to_path_buf() } else { forge_core::project::inside(root, &s.dir)? };
        let cmd = fill(&s.cmd, root);
        let mut c = Command::new(&cmd);
        c.args(args.iter().map(|a| fill(a, root))).envs(s.env.iter().map(|(k, v)| (k, fill(v, root)))).current_dir(dir).stdin(if s.leash { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
        forge_core::git::quiet(&mut c);
        let mut child = c.spawn().map_err(|e| format!("{name}: {cmd}: {e}"))?;
        // Программа на поводке сама заметит, что нас нет: в группе её оборвали бы посреди сохранения.
        if !s.leash { self.os.add(&child) }
        let log = Arc::new(Mutex::new(VecDeque::new()));
        for pipe in [child.stdout.take().map(|x| Box::new(x) as Box<dyn std::io::Read + Send>), child.stderr.take().map(|x| Box::new(x) as _)].into_iter().flatten() {
            let (log, echo) = (log.clone(), self.echo.then(|| name.clone()));
            std::thread::spawn(move || {
                let mut r = BufReader::new(pipe);
                let mut line = vec![];
                // Не каждая программа пишет в UTF-8: чужие байты не должны рвать чтение.
                while r.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) {
                    let t = String::from_utf8_lossy(&line).trim_end().to_string();
                    if let Some(n) = &echo && !t.is_empty() { println!("{}: {t}", say(n)) }
                    let mut l = log.lock().unwrap();
                    l.push_back(t);
                    if l.len() > 5000 { l.pop_front(); }
                    line.clear();
                }
            });
        }
        self.look = self.jobs.len();
        self.jobs.push(Job { name, child, log, ready: s.ready.clone(), leash: s.leash, is_ready: false, end: None });
        Ok(())
    }
    /// Каждый кадр: кто закончил, кто готов, что запускать дальше.
    pub fn tick(&mut self, root: &std::path::Path) -> Result<Option<String>, String> {
        let mut note = None;
        for j in self.jobs.iter_mut().filter(|j| j.end.is_none()) {
            if let Ok(Some(s)) = j.child.try_wait() { j.end = Some(s.code().unwrap_or(-1)); }
            if !j.is_ready && !j.ready.is_empty() && j.log.lock().unwrap().iter().any(|l| l.contains(&j.ready)) { j.is_ready = true; note = Some(tf!("{}: готово", j.name)) }
        }
        let step = self.jobs.get(self.first..).unwrap_or_default();
        if !step.is_empty() && self.profile.as_ref().is_some_and(|p| self.next < p.steps.len()) {
            let done = |j: &Job| if j.ready.is_empty() { j.end == Some(0) } else { j.is_ready };
            if step.iter().all(done) { self.step(root)? } else if let Some((j, c)) = step.iter().filter(|j| !done(j)).find_map(|j| Some((j, j.end?))) {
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
        for j in self.jobs.iter_mut().filter(|j| !j.leash) { let _ = j.child.kill(); let _ = j.child.wait(); }
        for j in &mut self.jobs { drop(j.child.stdin.take()) }
        let from = Instant::now();
        for j in self.jobs.iter_mut().filter(|j| j.leash) {
            while from.elapsed() < PATIENCE && matches!(j.child.try_wait(), Ok(None)) { std::thread::sleep(Duration::from_millis(20)) }
            let _ = j.child.kill();
            let _ = j.child.wait();
        }
        self.jobs.clear();
        self.profile = None;
        (self.next, self.first) = (0, 0);
    }
}
impl Drop for Runner {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Запуск из проекта без редактора: `forge run`. Идёт, пока не закроются все программы последнего шага или пока не попросят остановиться.
pub fn console(root: &std::path::Path, name: &str, vars: Vec<(String, String)>, stop: &AtomicBool) -> Result<(), String> {
    let project = forge_core::Project::load(root)?;
    let Some(p) = project.run.iter().find(|p| p.name == name).cloned() else { return Err(tf!("запуска «{name}» нет. Есть: {}", project.run.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", "))) };
    if let Some((k, _)) = vars.iter().find(|(k, _)| { let hole = format!("${{{k}}}"); !p.vars.contains_key(k) && !p.steps.iter().any(|s| s.copies.contains(&hole) || s.args.iter().any(|a| a.contains(&hole))) }) { return Err(tf!("у запуска «{name}» нет значения «{k}»")) }
    let all = p.steps.len();
    let mut r = Runner::default();
    r.echo = true;
    r.start(p, vars, root)?;
    while !stop.load(Relaxed) {
        if let Some(n) = r.tick(root)? { println!("{}", say(n)) }
        let (before, last) = r.jobs.split_at(r.first);
        if r.next >= all {
            if let Some(j) = before.iter().find(|j| !j.ready.is_empty() && j.end.is_some()) { return Err(tf!("{}: остановилось, код {}", j.name, j.end.unwrap_or(-1))) }
            if last.iter().all(|j| j.end.is_some()) { return match last.iter().find(|j| j.end != Some(0)) { Some(j) => Err(tf!("{}: остановилось, код {}", j.name, j.end.unwrap_or(-1))), None => Ok(()) } }
        }
        std::thread::sleep(Duration::from_millis(60));
    }
    Ok(())
}

/// Командная строка: папка, имя запуска, ключ=значение. Одна на `forge run` и `forge-run`.
pub fn command(a: &[&str]) -> Result<(), String> {
    let [dir, name, more @ ..] = a else { return Err(tl("forge-run папка имя [ключ=значение…]").into()) };
    let vars = more.iter().map(|x| x.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())).ok_or_else(|| tf!("нужно ключ=значение, а не «{x}»"))).collect::<Result<_, _>>()?;
    static STOP: AtomicBool = AtomicBool::new(false);
    ctrlc::set_handler(|| STOP.store(true, Relaxed)).map_err(|e| e.to_string())?;
    // Полный путь без «\\?\», который понимают не все программы.
    let root = std::path::Path::new(dir).canonicalize().map_err(|e| format!("{dir}: {e}"))?;
    let root = root.to_str().and_then(|s| s.strip_prefix(r"\\?\")).map(PathBuf::from).unwrap_or(root);
    console(&root, name, vars, &STOP)
}

/// Подстановки из JSON: {"players": 3}.
pub fn vars(v: &serde_json::Value) -> Vec<(String, String)> {
    v.as_object().map(|o| o.iter().map(|(k, v)| (k.clone(), v.as_str().map_or_else(|| v.to_string(), str::to_string))).collect()).unwrap_or_default()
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

#[cfg(test)]
mod tests {
    use super::*;
    /// Один «сервер» на поводке и три «клиента»: сервер стартует первым, а сохраняется, когда закрылись все.
    #[cfg(windows)]
    #[test]
    fn one_server_and_several_clients() {
        let dir = std::env::temp_dir().join(format!("forge-run-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("server.cmd"), "@echo up\r\n@findstr x\r\n@echo saved>saved.txt\r\n").unwrap();
        std::fs::write(dir.join("client.cmd"), "@if not exist saved.txt echo %1 of %2 >client%1.txt\r\n").unwrap();
        std::fs::write(dir.join("forge.project.json"), r#"{ "format": "forge.project/1", "name": "п", "run": [{ "name": "все", "vars": { "players": "2" }, "steps": [
            { "name": "С", "cmd": "cmd", "args": ["/c", ".\\server.cmd"], "ready": "up", "leash": true },
            { "name": "К", "cmd": "cmd", "args": ["/c", ".\\client.cmd", "${n}", "${copies}"], "copies": "${players}" }] }] }"#).unwrap();
        let go = |n: &str, v: &[(&str, &str)]| console(&dir, n, v.iter().map(|x| (x.0.into(), x.1.into())).collect(), &AtomicBool::new(false));
        go("все", &[("players", "3")]).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("client3.txt")).unwrap().trim(), "3 of 3");
        assert!(dir.join("client1.txt").exists() && dir.join("client2.txt").exists() && !dir.join("client4.txt").exists());
        assert!(dir.join("saved.txt").exists(), "сервер успел сохраниться");
        assert!(go("нет", &[]).unwrap_err().contains("все"));
        assert!(go("все", &[("player", "3")]).is_err(), "опечатка в имени");
        assert!(go("все", &[("players", "99")]).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
