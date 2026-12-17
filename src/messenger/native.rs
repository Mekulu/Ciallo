//! Minimal Windows Runtime ABI using the existing windows-core GUID type.
//! Slots and IIDs follow Windows.UI.Notifications metadata (IInspectable methods occupy 0..6).
//! QQ uses the system notification listener. WeChat uses Shell taskbar attention only.
use super::*;
use std::collections::VecDeque;
use std::ffi::c_void;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};
use windows::core::GUID;

type Raw = *mut c_void;
type Hr = i32;
#[repr(C)]
#[derive(Default)]
struct Rect { left: i32, top: i32, right: i32, bottom: i32 }
#[repr(C)]
#[derive(Default)]
struct WindowPlacement {
    size: u32,
    flags: u32,
    show: u32,
    min: [i32; 2],
    max: [i32; 2],
    normal: Rect,
}
#[repr(C)]
struct NotifyIconIdentifier {
    size: u32,
    hwnd: Raw,
    id: u32,
    guid: GUID,
}
const LISTENER_STATICS: GUID = GUID::from_u128(0xff6123cf_4386_4aa3_b73d_b804e5b63b23);
const TOAST_MANAGER_STATICS: GUID = GUID::from_u128(0x50ac103f_d235_4598_bbef_98fe4d1a3ad4);
const TOAST_MANAGER_HISTORY: GUID = GUID::from_u128(0x7ab93c52_0e48_4750_ba9d_1a4113981847);
const TOAST_HISTORY_WITH_ID: GUID = GUID::from_u128(0x3bc3d253_2f31_4092_9129_8ad5abf067da);
const XML_SELECTOR: GUID = GUID::from_u128(0x63dbba8b_d0db_4fe1_b745_f9433afdc25b);
const XML_SERIALIZER: GUID = GUID::from_u128(0x5cc5b382_e6dd_4991_abef_06d8d2e7bd0c);
const XML_ELEMENT: GUID = GUID::from_u128(0x2dfb8a1f_6b10_4ef8_9f83_efcce8faec37);
const ASYNC_INFO: GUID = GUID::from_u128(0x00000036_0000_0000_c000_000000000046);

#[link(name="runtimeobject")]
extern "system" {
    fn RoInitialize(kind: u32) -> Hr;
    fn RoUninitialize();
    fn RoGetActivationFactory(name: Raw, iid: *const GUID, factory: *mut Raw) -> Hr;
    fn WindowsCreateString(text: *const u16, len: u32, result: *mut Raw) -> Hr;
    fn WindowsDeleteString(text: Raw) -> Hr;
    fn WindowsGetStringRawBuffer(text: Raw, len: *mut u32) -> *const u16;
}
#[link(name="user32")]
extern "system" {
    fn EnumWindows(callback: extern "system" fn(Raw,isize)->i32, data: isize) -> i32;
    fn GetWindowThreadProcessId(hwnd: Raw, pid: *mut u32) -> u32;
    fn IsWindowVisible(hwnd: Raw) -> i32;
    fn GetWindowRect(hwnd: Raw, rect: *mut Rect) -> i32;
    fn GetWindow(hwnd: Raw, relation: u32) -> Raw;
    fn GetWindowTextW(hwnd: Raw, text: *mut u16, max: i32) -> i32;
    fn GetClassNameW(hwnd: Raw, name: *mut u16, max: i32) -> i32;
    fn GetWindowPlacement(hwnd: Raw, placement: *mut WindowPlacement) -> i32;
    fn GetForegroundWindow() -> Raw;
    fn AllowSetForegroundWindow(pid: u32) -> i32;
    fn SendMessageTimeoutW(hwnd: Raw, msg: u32, w: usize, l: isize, flags: u32, ms: u32, result: *mut usize) -> isize;
}
#[link(name="kernel32")]
extern "system" {
    fn OpenProcess(access:u32,inherit:i32,pid:u32)->isize;
    fn QueryFullProcessImageNameW(process:isize,flags:u32,text:*mut u16,size:*mut u32)->i32;
    fn CloseHandle(handle:isize)->i32;
}
#[link(name="shell32")]
extern "system" {
    fn ShellExecuteW(hwnd:Raw,verb:*const u16,file:*const u16,args:*const u16,dir:*const u16,show:i32)->isize;
    fn Shell_NotifyIconGetRect(id: *const NotifyIconIdentifier, rect: *mut Rect) -> Hr;
}

fn wide(s:&str)->Vec<u16>{s.encode_utf16().chain(Some(0)).collect()}
fn checked(hr:Hr)->Result<(),String>{if hr>=0{Ok(())}else{Err(format!("Windows 通知接口不可用（0x{:08X}）。请确认 Windows 通知访问权限及应用身份。",hr as u32))}}
struct Text(Raw);
impl Text {
    fn new(s:&str)->Result<Self,String>{let wide:Vec<u16>=s.encode_utf16().collect();let mut p=std::ptr::null_mut();unsafe{checked(WindowsCreateString(wide.as_ptr(),wide.len() as u32,&mut p))?;}Ok(Self(p))}
    unsafe fn value(&self)->String{let mut len=0;let ptr=WindowsGetStringRawBuffer(self.0,&mut len);if ptr.is_null(){String::new()}else{String::from_utf16_lossy(std::slice::from_raw_parts(ptr,len as usize))}}
}
impl Drop for Text{fn drop(&mut self){unsafe{WindowsDeleteString(self.0);}}}
struct Com(Raw);
impl Com {
    unsafe fn take(raw:Raw)->Result<Self,String>{if raw.is_null(){Err("Windows 通知未返回可用对象".into())}else{Ok(Self(raw))}}
    unsafe fn method<T:Copy>(&self,slot:usize)->T{let table=*(self.0 as *const *const usize);std::mem::transmute_copy(&*table.add(slot))}
    unsafe fn object(&self,slot:usize)->Result<Self,String>{let f:unsafe extern "system" fn(Raw,*mut Raw)->Hr=self.method(slot);let mut p=std::ptr::null_mut();checked(f(self.0,&mut p))?;Self::take(p)}
    unsafe fn string(&self,slot:usize)->Result<String,String>{let f:unsafe extern "system" fn(Raw,*mut Raw)->Hr=self.method(slot);let mut p=std::ptr::null_mut();checked(f(self.0,&mut p))?;Ok(Text(p).value())}
    unsafe fn u32(&self,slot:usize)->Result<u32,String>{let f:unsafe extern "system" fn(Raw,*mut u32)->Hr=self.method(slot);let mut value=0;checked(f(self.0,&mut value))?;Ok(value)}
    unsafe fn i64(&self,slot:usize)->Result<i64,String>{let f:unsafe extern "system" fn(Raw,*mut i64)->Hr=self.method(slot);let mut value=0;checked(f(self.0,&mut value))?;Ok(value)}
    unsafe fn query(&self,iid:&GUID)->Result<Self,String>{let f:unsafe extern "system" fn(Raw,*const GUID,*mut Raw)->Hr=self.method(0);let mut p=std::ptr::null_mut();checked(f(self.0,iid,&mut p))?;Self::take(p)}
    unsafe fn at(&self,index:u32)->Result<Self,String>{let f:unsafe extern "system" fn(Raw,u32,*mut Raw)->Hr=self.method(6);let mut p=std::ptr::null_mut();checked(f(self.0,index,&mut p))?;Self::take(p)}
    unsafe fn with_text(&self, slot: usize, value: &str) -> Result<Raw, String> {
        let f: unsafe extern "system" fn(Raw, Raw, *mut Raw) -> Hr = self.method(slot);
        let value = Text::new(value)?;
        let mut result = std::ptr::null_mut();
        checked(f(self.0, value.0, &mut result))?;
        Ok(result)
    }
}
impl Drop for Com{fn drop(&mut self){unsafe{let release:unsafe extern "system" fn(Raw)->u32=self.method(2);release(self.0);}}}

unsafe fn factory(class: &str, iid: &GUID) -> Result<Com, String> {
    let name = Text::new(class)?;
    let mut value = std::ptr::null_mut();
    checked(RoGetActivationFactory(name.0, iid, &mut value))?;
    Com::take(value)
}
unsafe fn listener()->Result<Com,String>{
    factory("Windows.UI.Notifications.Management.UserNotificationListener", &LISTENER_STATICS)?.object(6)
}
unsafe fn check_qq_channel() -> Result<(), String> {
    let manager = factory("Windows.UI.Notifications.ToastNotificationManager", &TOAST_MANAGER_STATICS)?;
    let id = Text::new("QQ")?;
    let create: unsafe extern "system" fn(Raw, Raw, *mut Raw) -> Hr = manager.method(7);
    let mut notifier = std::ptr::null_mut();
    checked(create(manager.0, id.0, &mut notifier))?;
    let setting = Com::take(notifier)?.u32(8)?;
    match setting {
        0 => Ok(()),
        1 => Err("Windows 已关闭 QQ 通知，请在系统通知设置中开启 QQ。".into()),
        2 => Err("Windows 已关闭应用通知，请在系统通知设置中开启。".into()),
        _ => Err("Windows 当前限制 QQ 发送系统通知，请检查系统通知设置。".into()),
    }
}
// AsyncInfo Status is queried on its own interface; the operation's GetResults is slot 8.
unsafe fn complete(operation:&Com)->Result<bool,String>{
    let info=operation.query(&ASYNC_INFO)?;
    match info.u32(7)? {0=>Ok(false),1=>Ok(true),2=>Err("通知请求已取消".into()),_=>{let error=info.u32(8)?;checked(error as i32)?;Err("通知请求未完成".into())}}
}
unsafe fn cancel(operation:&Com){if let Ok(info)=operation.query(&ASYNC_INFO){let f:unsafe extern "system" fn(Raw)->Hr=info.method(9);f(info.0);}}
unsafe fn access_status(listener:&Com)->Result<u32,String>{listener.u32(7)}

fn qq_app(id:&str)->bool{
    let id=id.to_ascii_lowercase();
    let identity: String = id.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    !identity.contains("qqmusic") && (id=="qq"||id=="com.tencent.qq"||id.starts_with("tencent.qq")||id.starts_with("com.tencent.qq.")||id.starts_with("qq_"))
}
unsafe fn read_one(item:Com)->Result<Option<(String, Message)>,String>{
    let app=item.object(7)?.string(7)?;
    if !qq_app(&app){return Ok(None)}
    let id=item.u32(8)?;
    let ticks=item.i64(9)?;
    let at=(ticks/10_000-11_644_473_600_000).max(0) as u64;
    let (title, body) = message_text(toast_text(&item).unwrap_or_default());
    Ok(Some((app, Message{id:format!("qq:{id}:{ticks}"),source:"qq".into(),title,body,at,conversation:None,avatar:None,chat_target:None})))
}

fn message_text(words: Vec<String>) -> (String, String) {
    let mut words = words.into_iter().filter(|word| !word.trim().is_empty());
    let title = words.next().unwrap_or_else(|| "QQ".into());
    (title, words.collect::<Vec<_>>().join("\n"))
}

unsafe fn toast_text(item: &Com) -> Result<Vec<String>, String> {
    let visual = item.object(6)?.object(8)?;
    let binding_name = Text::new("ToastGeneric")?;
    let get_binding: unsafe extern "system" fn(Raw, Raw, *mut Raw) -> Hr = visual.method(9);
    let mut binding = std::ptr::null_mut();
    checked(get_binding(visual.0, binding_name.0, &mut binding))?;
    let texts = Com::take(binding)?.object(11)?;
    let mut words = Vec::new();
    for i in 0..texts.u32(7)?.min(20) {
        if let Ok(text) = texts.at(i).and_then(|item| item.string(6)) { words.push(text); }
    }
    Ok(words)
}

fn percent_decode(source: &str, plus_is_space: bool) -> Option<String> {
    let mut output = Vec::new();
    let mut input = source.bytes();
    while let Some(byte) = input.next() {
        if byte == b'%' {
            let digit = |byte| (byte as char).to_digit(16).map(|value| value as u8);
            output.push(digit(input.next()?)? * 16 + digit(input.next()?)?);
        } else if plus_is_space && byte == b'+' { output.push(b' '); }
        else { output.push(byte); }
    }
    String::from_utf8(output).ok()
}

fn command(target: &str) -> Option<String> {
    let rest = target.strip_prefix("ntqq-notification://")?;
    let (host, query) = rest.split_once('?')?;
    let host = host.split('/').next()?;
    if host.is_empty() || !host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.')) { return None; }
    query.split('#').next()?.split('&').filter_map(|pair| pair.split_once('='))
        .find_map(|(key, value)| (key == "subcmd" && !value.is_empty()).then(|| percent_decode(value, true)).flatten())
}

fn qq_chat_target(activation: &str, target: String) -> Option<String> {
    (activation == "protocol" && !target.chars().any(|c| c.is_whitespace() || c.is_control())
        && command(&target).is_some()).then_some(target)
}

fn qq_conversation(app: &str, target: &str) -> Option<(String, &'static str)> {
    let command = command(target)?;
    let fields: HashMap<_, _> = command.split(';').filter_map(|field| field.split_once('=')).collect();
    let kind = *fields.get("chatType")?;
    let directory = match kind { "1" => "user", "2" => "group", _ => return None };
    let account = *fields.get("fuin")?;
    let peer = *fields.get("peerUid")?;
    if account.is_empty() || peer.is_empty() || peer == "0" { return None; }
    let mut hash = DefaultHasher::new();
    (app, account, kind, peer).hash(&mut hash);
    Some((format!("qq-{:016x}", hash.finish()), directory))
}

fn qq_avatar_path(source: &str, directory: &str) -> Option<PathBuf> {
    let path = PathBuf::from(source);
    let path = if path.is_absolute() { path } else {
        let path = percent_decode(source.strip_prefix("file:///")?, false)?;
        PathBuf::from(path.replace('/', "\\"))
    };
    let path = path.canonicalize().ok()?;
    let parts: Vec<_> = path.components().filter_map(|part| part.as_os_str().to_str()).collect();
    let cached = parts.windows(3).any(|parts| parts[0].eq_ignore_ascii_case("nt_data")
        && parts[1].eq_ignore_ascii_case("avatar") && parts[2].eq_ignore_ascii_case(directory));
    (cached && path.is_file()).then_some(path)
}

struct ToastDetails {
    target: String,
    conversation: Option<String>,
    avatar: Option<PathBuf>,
}

struct ToastMatches {
    count: usize,
    details: Option<ToastDetails>,
}

impl ToastMatches {
    fn add(&mut self, another: &Option<ToastDetails>) {
        self.count += 1;
        let existing = self.details.as_ref().and_then(|details| details.conversation.as_ref());
        let incoming = another.as_ref().and_then(|details| details.conversation.as_ref());
        if existing.is_none() || existing != incoming {
            self.details = None;
        }
    }
}

type ToastTargets = HashMap<(String, String), ToastMatches>;

unsafe fn qq_toast_avatar(selector: &Com, directory: &str) -> Option<PathBuf> {
    let image = Com::take(selector.with_text(6, "/toast/visual/binding//image[@placement='appLogoOverride']").ok()?).ok()?;
    let element = image.query(&XML_ELEMENT).ok()?;
    let src = Text(element.with_text(7, "src").ok()?).value();
    qq_avatar_path(&src, directory)
}

unsafe fn qq_toast_targets(app: &str) -> Result<ToastTargets, String> {
    let manager = factory("Windows.UI.Notifications.ToastNotificationManager", &TOAST_MANAGER_HISTORY)?;
    let history = manager.object(6)?.query(&TOAST_HISTORY_WITH_ID)?;
    let toasts = Com::take(history.with_text(7, app)?)?;
    let mut targets: ToastTargets = HashMap::new();
    for i in 0..toasts.u32(7)? {
        let xml = toasts.at(i)?.object(6)?;
        let selector = xml.query(&XML_SELECTOR)?;
        let nodes = Com::take(selector.with_text(7, "/toast/visual/binding[@template='ToastGeneric']//text")?)?;
        let mut words = Vec::new();
        for j in 0..nodes.u32(6)?.min(20) {
            let get: unsafe extern "system" fn(Raw, u32, *mut Raw) -> Hr = nodes.method(7);
            let mut node = std::ptr::null_mut();
            checked(get(nodes.0, j, &mut node))?;
            words.push(Com::take(node)?.query(&XML_SERIALIZER)?.string(7)?);
        }
        let root = xml.object(8)?;
        let activation = Text(root.with_text(7, "activationType")?).value();
        let launch = Text(root.with_text(7, "launch")?).value();
        let details = qq_chat_target(&activation, launch).map(|target| {
            let (conversation, avatar) = match qq_conversation(app, &target) {
                Some((key, directory)) => (Some(key), qq_toast_avatar(&selector, directory)),
                None => (None, None),
            };
            ToastDetails { target, conversation, avatar }
        });
        targets.entry(message_text(words)).and_modify(|matched| matched.add(&details))
            .or_insert(ToastMatches { count: 1, details });
    }
    Ok(targets)
}

#[derive(Default)]
struct QqAvatarCache(VecDeque<(PathBuf, Avatar)>);

impl QqAvatarCache {
    fn get(&mut self, path: &std::path::Path) -> Option<Avatar> {
        let (path, avatar) = match self.0.iter().position(|(cached, _)| cached == path) {
            Some(index) => self.0.remove(index)?,
            None => (path.to_owned(), Avatar::load(path)?),
        };
        if self.0.len() >= 64 { self.0.pop_front(); }
        self.0.push_back((path, avatar.clone()));
        Some(avatar)
    }
}

#[cfg(test)]
#[test]
fn repeated_qq_avatar_uses_the_decoded_image() {
    let path = std::env::temp_dir().join(format!("ciallo-qq-avatar-{}.png", std::process::id()));
    std::fs::write(&path, include_bytes!("../../assets/icons/qq.png")).unwrap();
    let mut cache = QqAvatarCache::default();
    let first = cache.get(&path).expect("first QQ avatar");
    assert!(first.0.has_mipmaps());
    std::fs::remove_file(&path).unwrap();
    assert_eq!(cache.get(&path), Some(first));
}

fn attach_qq_targets(items: &mut [(String, Message)], avatars: &mut QqAvatarCache) {
    let apps: std::collections::HashSet<_> = items.iter().map(|(app, _)| app.clone()).collect();
    for app in apps {
        let Ok(targets) = (unsafe { qq_toast_targets(&app) }) else { continue };
        // WinRT's listener supplies the receipt ID, while the toast history supplies its link.
        // Repeated text is safe to match when all copies point to the same conversation.
        for index in 0..items.len() {
            let (source, item) = &items[index];
            if source != &app { continue }
            let key = (item.title.clone(), item.body.clone());
            let Some(ToastMatches { count, details: Some(details) }) = targets.get(&key) else { continue };
            if items.iter().filter(|(source, item)| source == &app && item.title == key.0 && item.body == key.1).count() == *count {
                let item = &mut items[index].1;
                item.chat_target = Some(details.target.clone());
                item.conversation = details.conversation.clone();
                item.avatar = details.avatar.as_deref().and_then(|path| avatars.get(path));
            }
        }
    }
}

type QqReceipts = Vec<(String, Message)>;

fn read_notifications(stop:&AtomicBool)->Result<(u32,QqReceipts),String>{unsafe{
    let listener=listener()?;
    let status=access_status(&listener)?;
    if status!=1{return Ok((status,vec![]))}
    check_qq_channel()?;
    let f:unsafe extern "system" fn(Raw,u32,*mut Raw)->Hr=listener.method(10);
    let mut operation=std::ptr::null_mut();checked(f(listener.0,1,&mut operation))?;
    let operation=Com::take(operation)?;let start=Instant::now();
    while !complete(&operation)?{if stop.load(Ordering::SeqCst)||start.elapsed()>Duration::from_secs(5){cancel(&operation);return Err("读取系统通知超时，请稍后重试".into())}std::thread::sleep(Duration::from_millis(15));}
    let list=operation.object(8)?;
    let mut items=Vec::new();
    for i in 0..list.u32(7)?.min(1000){if let Ok(Some(item))=list.at(i).and_then(|item|read_one(item)){items.push(item)}}
    Ok((1,items))
}}

pub fn monitor(stop: Arc<AtomicBool>) {
    let initialized = unsafe { RoInitialize(1) >= 0 };
    let (requests, request_rx) = std::sync::mpsc::sync_channel::<(u64, QqReceipts)>(1);
    let (results, result_rx) = std::sync::mpsc::channel();
    let detail = std::thread::spawn(move || {
        let initialized = unsafe { RoInitialize(1) >= 0 };
        let mut avatars = QqAvatarCache::default();
        while let Ok((generation, mut receipts)) = request_rx.recv() {
            attach_qq_targets(&mut receipts, &mut avatars);
            if results.send((generation, receipts)).is_err() { break; }
        }
        if initialized { unsafe { RoUninitialize(); } }
    });
    let mut last = None;
    let mut attempts: u8 = 0;
    let mut foreground_revision = 0;
    let mut was_foreground = false;
    while !stop.load(Ordering::Relaxed) {
        let (enabled, generation) = {
            let state = history().lock().unwrap();
            (state.qq_enabled && state.qq_status != "requesting", state.qq_generation)
        };
        let mut delay = Duration::from_secs(1);
        if enabled {
            let result = read_notifications(&stop);
            let foreground = qq_is_foreground();
            let mut h = history().lock().unwrap();
            if h.qq_enabled && h.qq_generation == generation {
                match result {
                    Ok((1, receipts)) => {
                        delay = Duration::from_millis(200);
                        let has_receipts = !receipts.is_empty();
                        h.qq_status = "listening".into();
                        h.qq_message = if has_receipts { String::new() } else { "等待 QQ 的新系统通知".into() };
                        if last.as_ref() != Some(&(generation, receipts.clone())) {
                            last = Some((generation, receipts.clone()));
                            attempts = 3;
                        }
                        if attempts > 0 && requests.try_send((generation, receipts.clone())).is_ok() { attempts -= 1; }
                        h.sync_qq(receipts.into_iter().map(|(_, message)| message).collect());
                        // The shell hook records even a brief visit to QQ between polls.
                        if foreground || was_foreground || foreground_revision != h.foreground_revision {
                            h.clear(Some("qq"));
                            foreground_revision = h.foreground_revision;
                        }
                        was_foreground = foreground;
                    }
                    Ok((2, _)) => {
                        h.qq_status = "denied".into();
                        h.qq_message = "请在 Windows 设置中允许通知访问。".into();
                    }
                    Ok(_) => {
                        h.qq_status = "permission".into();
                        h.qq_message = "允许访问后可接收 QQ 系统通知。".into();
                    }
                    Err(error) => {
                        h.qq_status = "unavailable".into();
                        h.qq_message = error;
                    }
                }
            }
        } else {
            last = None;
        }
        for (generation, receipts) in result_rx.try_iter() {
            let mut h = history().lock().unwrap();
            if h.qq_enabled && h.qq_generation == generation {
                h.enrich_qq(receipts.into_iter().map(|(_, message)| message).collect());
            }
        }
        std::thread::park_timeout(delay);
    }
    drop(requests);
    drop(result_rx);
    let _ = detail.join();
    if initialized { unsafe { RoUninitialize(); } }
}

unsafe fn executable(hwnd:isize)->Option<String>{
    let mut pid=0;GetWindowThreadProcessId(hwnd as Raw,&mut pid);if pid==0{return None}
    let process=OpenProcess(0x1000,0,pid);if process==0{return None}
    let mut text=[0u16;32768];let mut len=text.len() as u32;
    let ok=QueryFullProcessImageNameW(process,0,text.as_mut_ptr(),&mut len);CloseHandle(process);
    if ok==0{return None}Some(String::from_utf16_lossy(&text[..len as usize]).rsplit(['\\','/']).next()?.to_ascii_lowercase())
}
fn matches(source:&str,name:&str)->bool{match source{"qq"=>name=="qq.exe","wechat"=>matches!(name,"wechat.exe"|"weixin.exe"),_=>false}}

fn qq_is_foreground() -> bool {
    unsafe {
        let hwnd = GetForegroundWindow();
        !hwnd.is_null() && executable(hwnd as isize).is_some_and(|name| matches("qq", &name))
    }
}

struct Access {
    operation: Option<Com>,
    started: Instant,
    initialized: bool,
}

impl Drop for Access {
    fn drop(&mut self) {
        if let Some(operation) = self.operation.take() { unsafe { cancel(&operation); } }
        if self.initialized { unsafe { RoUninitialize(); } }
    }
}
thread_local! { static ACCESS: std::cell::RefCell<Option<Access>> = const { std::cell::RefCell::new(None) }; }
static GRANTED: std::sync::atomic::AtomicBool = AtomicBool::new(false);

fn finish_access(result: Result<u32, String>) {
    let (status, message) = match result {
        Ok(1) => { GRANTED.store(true, Ordering::Relaxed); ("starting", String::new()) }
        Ok(2) => ("denied", "通知访问未获允许，可在 Windows 设置中开启。".into()),
        Ok(_) => ("permission", "请在 Windows 提示中允许通知访问。".into()),
        Err(error) => ("unavailable", error),
    };
    let mut h = history().lock().unwrap();
    h.qq_status = status.into();
    h.qq_message = message;
}

pub fn authorize() {
    ACCESS.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_some() { return; }
        let initialized = unsafe { RoInitialize(0) >= 0 };
        let mut access = Access { operation: None, started: Instant::now(), initialized };
        let operation = unsafe {
            listener().and_then(|listener| match access_status(&listener)? {
                0 => listener.object(6).map(Ok),
                granted => Ok(Err(granted)),
            })
        };
        match operation {
            Ok(Ok(operation)) => {
                access.operation = Some(operation);
                *slot = Some(access);
                let mut h = history().lock().unwrap();
                h.qq_generation += 1;
                h.baseline = false;
                h.seen.clear();
                h.qq_status = "requesting".into();
                h.qq_message = "请在 Windows 提示中允许通知访问。".into();
            }
            Ok(Err(status)) => finish_access(Ok(status)),
            Err(error) => finish_access(Err(error)),
        }
    });
}

pub fn poll_authorization() -> bool {
    ACCESS.with(|slot| {
        let mut slot = slot.borrow_mut();
        let Some(access) = slot.as_mut() else { return };
        let Some(operation) = &access.operation else { return };
        let result = unsafe {
            match complete(operation) {
                Ok(false) if access.started.elapsed() < Duration::from_secs(60) => return,
                Ok(false) => { cancel(operation); Err("等待通知授权超时，可再次重试。".into()) }
                Ok(true) => operation.u32(8),
                Err(error) => Err(error),
            }
        };
        access.operation = None;
        slot.take();
        finish_access(result);
    });
    GRANTED.swap(false, Ordering::Relaxed)
}

pub fn focus_wechat(hwnd: isize) -> bool {
    unsafe { executable(hwnd) }.is_some_and(|name| matches("wechat", &name))
        && crate::jump_native::activate_window(windows::Win32::Foundation::HWND(hwnd as *mut _))
}

pub fn settings(banners: bool)->Result<(),String>{unsafe{
    let page=if banners {"ms-settings:notifications"} else {"ms-settings:privacy-notifications"};
    let result=ShellExecuteW(std::ptr::null_mut(),wide("open").as_ptr(),wide(page).as_ptr(),std::ptr::null(),std::ptr::null(),1);
    if result>32{Ok(())}else{Err("无法打开 Windows 通知设置".into())}
}}

#[derive(Default)]
struct QqWindows {
    main: Vec<(Raw, u32, i64)>,
    tray: Vec<(Raw, u32)>,
}

impl QqWindows {
    fn collect() -> Self {
        let mut result = Self::default();
        unsafe { EnumWindows(collect_qq, &mut result as *mut Self as isize); }
        result
    }

    fn visible(&self, pid: Option<u32>) -> Option<Raw> {
        unsafe {
            let front = GetForegroundWindow();
            self.main.iter()
                .filter(|&&(hwnd, owner, _)| pid.is_none_or(|pid| owner == pid) && IsWindowVisible(hwnd) != 0)
                .max_by_key(|&&(hwnd, _, area)| (hwnd == front, area))
                .map(|&(hwnd, _, _)| hwnd)
        }
    }
}

extern "system" fn collect_qq(hwnd: Raw, data: isize) -> i32 {
    unsafe {
        let mut class = [0u16; 64];
        let len = GetClassNameW(hwnd, class.as_mut_ptr(), class.len() as i32);
        let class = String::from_utf16_lossy(&class[..len as usize]);
        let tray = class == "Electron_NotifyIconHostWindow";
        if !tray {
            if !matches!(class.as_str(), "Chrome_WidgetWin_1" | "TXGuiFoundation") || !GetWindow(hwnd, 4).is_null() {
                return 1;
            }
            let mut title = [0u16; 16];
            if GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32) != 2 || title[..2] != [b'Q' as u16; 2] {
                return 1;
            }
        }
        if !executable(hwnd as isize).is_some_and(|name| matches("qq", &name)) {
            return 1;
        }
        let result = &mut *(data as *mut QqWindows);
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if tray {
            result.tray.push((hwnd, pid));
        } else {
            let mut placement = WindowPlacement { size: std::mem::size_of::<WindowPlacement>() as u32, ..Default::default() };
            if GetWindowPlacement(hwnd, &mut placement) != 0 {
                let width = placement.normal.right - placement.normal.left;
                let height = placement.normal.bottom - placement.normal.top;
                if width >= 300 && height >= 250 {
                    result.main.push((hwnd, pid, i64::from(width) * i64::from(height)));
                }
            }
        }
    }
    1
}

fn foreground_qq(hwnd: Raw) -> Result<(), String> {
    if crate::jump_native::activate_window(windows::Win32::Foundation::HWND(hwnd)) {
        Ok(())
    } else {
        Err("无法将 QQ 切换到前台，请从任务栏打开 QQ".into())
    }
}

fn open_qq() -> Result<(), String> {
    let windows = QqWindows::collect();
    if let Some(hwnd) = windows.visible(None) {
        return foreground_qq(hwnd);
    }
    let mut trays = windows.tray.iter().filter(|&&(_, pid)| windows.main.is_empty() || windows.main.iter().any(|&(_, owner, _)| owner == pid));
    let &(tray, pid) = trays.next().ok_or("请先启动并登录 QQ，或从系统托盘打开 QQ")?;
    if trays.next().is_some() {
        return Err("检测到多个 QQ 托盘入口，请从系统托盘选择".into());
    }
    // QQNT uses Electron's tray host. Resolve the live icon ID before sending its double-click.
    let lookup_deadline = Instant::now() + Duration::from_secs(1);
    let mut icon = NotifyIconIdentifier { size: std::mem::size_of::<NotifyIconIdentifier>() as u32, hwnd: tray, id: 0, guid: GUID::zeroed() };
    let mut found = None;
    for id in 2..=256 {
        if Instant::now() >= lookup_deadline {
            return Err("查询 QQ 托盘图标超时，请从系统托盘打开 QQ".into());
        }
        icon.id = id;
        if unsafe { Shell_NotifyIconGetRect(&icon, &mut Rect::default()) } >= 0 && found.replace(id).is_some() {
            return Err("检测到多个 QQ 托盘图标，请从系统托盘打开 QQ".into());
        }
    }
    let id = found.ok_or("QQ 托盘图标尚未就绪，请从系统托盘打开 QQ")?;
    unsafe {
        AllowSetForegroundWindow(pid);
        for event in [0x0201, 0x0202, 0x0203, 0x0202] {
            if SendMessageTimeoutW(tray, 0x8001, id as usize, event, 0x23, 500, std::ptr::null_mut()) == 0 {
                return Err("QQ 未响应托盘唤回，请从系统托盘打开 QQ".into());
            }
        }
    }
    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline {
        if let Some(hwnd) = QqWindows::collect().visible(Some(pid)) {
            return foreground_qq(hwnd);
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err("QQ 主窗口未恢复，请从系统托盘打开 QQ".into())
}

struct Search<'a>{source:&'a str,best:isize,area:i64}
extern "system" fn collect(hwnd:Raw,data:isize)->i32{unsafe{
    let search=&mut *(data as *mut Search<'_>);
    if !GetWindow(hwnd,4).is_null(){return 1} // Owned popup windows are not the app's main window.
    if executable(hwnd as isize).is_some_and(|name|matches(search.source,&name)){
        let mut rect=Rect::default();GetWindowRect(hwnd,&mut rect);
        let area=(rect.right-rect.left).max(0) as i64*(rect.bottom-rect.top).max(0) as i64;
        let score=area+if IsWindowVisible(hwnd)!=0{1_i64<<50}else{0};
        if search.best==0||score>search.area{search.best=hwnd as isize;search.area=score;}
    }1
}}
pub fn open(source:&str)->Result<(),String>{unsafe{
    if source=="qq"{return open_qq()}
    let mut search=Search{source,best:0,area:0};EnumWindows(collect,&mut search as *mut _ as isize);
    if search.best==0{return Err("请先启动并登录微信".into())}
    if crate::jump_native::activate_window(windows::Win32::Foundation::HWND(search.best as *mut _)){Ok(())}else{Err("无法切换到应用窗口，请从任务栏打开".into())}
}}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn source_matching_does_not_take_other_tencent_apps(){assert!(qq_app("QQ"));assert!(qq_app("Tencent.QQ"));assert!(!qq_app("QQMusic"));assert!(!qq_app("Tencent.QQMusic"));assert!(!qq_app("com.tencent.qq.musicplayer.qqmusic"));assert!(!qq_app("com.tencent.wechat"));assert!(matches("wechat","weixin.exe"));assert!(!matches("qq","qqmusic.exe"));}

    #[test]
    #[ignore = "reads local Windows notification status without requesting access"]
    fn local_qq_access_status() {
        let initialized = unsafe { RoInitialize(1) >= 0 };
        println!("QQ access: {:?}", unsafe { listener().and_then(|listener| access_status(&listener)) });
        let result = read_notifications(&AtomicBool::new(false));
        println!("QQ snapshot: {:?}", result.map(|(status, receipts)| (status, receipts.len())));
        if initialized { unsafe { RoUninitialize(); } }
    }

    #[test]
    fn notification_route_identifies_qq_conversation_and_avatar_kind() {
        let target = |command: &str| {
            qq_conversation("QQ", &format!("ntqq-notification://notification?subcmd={command}")).unwrap()
        };
        let (group, directory) = target("open;chatType=2;peerUid=123;fuin=456;peerName=项目群;");
        assert_eq!(directory, "group");
        assert_eq!(group, target("open;chatType=2;peerUid=123;fuin=456;peerName=改名后;").0);
        assert_ne!(group, target("open;chatType=2;peerUid=123;fuin=789;").0);
        let (private, directory) = target("open;chatType=1;peerUid=123;fuin=456;");
        assert_eq!(directory, "user");
        assert_ne!(group, private);
    }
}
