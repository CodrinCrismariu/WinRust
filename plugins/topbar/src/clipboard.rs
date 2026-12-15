//! Win+V: the clipboard history panel. The list is Windows' own history (texts and images, also from before the bar
//! started), read through the same API its panel uses; a pick goes back on the clipboard and is pasted into the window that
//! was in front. With that history switched off the panel lists the texts `hist` saw.
use super::*;
use windows::{
    ApplicationModel::DataTransfer::{Clipboard, ClipboardHistoryItem, ClipboardHistoryItemsResultStatus, DataPackageView, SetHistoryItemAsContentStatus, StandardDataFormats},
    Storage::Streams::{Buffer, DataReader, InputStreamOptions},
};
use windows_sys::Win32::Graphics::GdiPlus::{GdipCreateBitmapFromStream, GdipDisposeImage, GdipDrawImageRectI, GdipGetImageHeight, GdipGetImageWidth, GdipSetInterpolationMode, GpBitmap, InterpolationModeHighQualityBicubic};

// logical px
const W: i32 = 360;
const H: i32 = 480;
const HEAD: i32 = 52; // title and "Clear all"
const PAD: i32 = 12; // air around the list
const GAP: i32 = 8; // between cards
const IN: i32 = 12; // air inside a card
const IMG_H: i32 = 160; // the tallest image; its card is as tall as it needs
const LINES: i32 = 4; // the most lines of a text shown
const NEWS: u32 = WM_APP + 1; // the reader thread left something in INBOX

enum Body {
    Text(String),
    Image(Option<Thumb>), // None while it is being read
}

/// A bitmap of ours, freed with its card.
struct Thumb {
    bmp: isize,
    w: i32,
    h: i32,
}

impl Drop for Thumb {
    fn drop(&mut self) {
        unsafe { DeleteObject(self.bmp as _) };
    }
}

struct Entry {
    id: String,
    item: Option<ClipboardHistoryItem>, // None: a text of `hist`
    body: Body,
}

enum News {
    List(Vec<Entry>),
    Thumb(String, Thumb),
    Unavailable,
}

#[derive(Clone, Copy, PartialEq)]
enum Hit {
    None,
    Item(usize),
    Delete(usize),
    Clear,
}

static INBOX: Mutex<Vec<(u32, News)>> = Mutex::new(Vec::new()); // with the number of the reading they belong to

thread_local! {
    static WND: Cell<HWND> = const { Cell::new(null_mut()) };
    static TARGET: Cell<HWND> = const { Cell::new(null_mut()) }; // the window that gets the paste
    static ENTRIES: RefCell<Vec<Entry>> = const { RefCell::new(Vec::new()) }; // kept, so the panel opens full and then catches up
    static HEIGHTS: RefCell<Vec<i32>> = const { RefCell::new(Vec::new()) }; // of the cards, real px
    static READING: Cell<u32> = const { Cell::new(0) };
    pub(crate) static SAMPLES: Cell<bool> = const { Cell::new(false) }; // `--preview clipboard`
    static LOADED: Cell<bool> = const { Cell::new(false) };
    static SCROLL: Cell<i32> = const { Cell::new(0) };
    static SEL: Cell<usize> = const { Cell::new(0) };
    static OVER: Cell<Hit> = const { Cell::new(Hit::None) };
    static OPENED: Cell<(u64, i32, i32)> = const { Cell::new((0, 0, 0)) }; // when, and the final place
}

// ---------- reading ----------

/// The first lines of a text, as much as a card can show.
fn excerpt(s: &str) -> String {
    let s: String = s.trim().chars().take(600).collect();
    s.replace("\r\n", "\n").replace('\r', "\n").replace('\t', "    ")
}

/// Windows' clipboard API only answers on single-threaded apartments (RO_E_UNSUPPORTED_FROM_MTA elsewhere).
unsafe fn com() {
    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
}

/// The history, newest first, or why there is none.
fn history() -> Result<Vec<ClipboardHistoryItem>, String> {
    let e = |step: &'static str| move |e: windows::core::Error| format!("{step}: {:08x}", e.code().0);
    if !Clipboard::IsHistoryEnabled().map_err(e("enabled"))? {
        return Err("switched off".into());
    }
    let r = Clipboard::GetHistoryItemsAsync().map_err(e("ask"))?.join().map_err(e("wait"))?;
    match r.Status().map_err(e("status"))? {
        ClipboardHistoryItemsResultStatus::Success => Ok(r.Items().map_err(e("items"))?.into_iter().collect()),
        s => Err(format!("refused: status {}", s.0)),
    }
}

fn has(v: &DataPackageView, format: windows::core::Result<windows::core::HSTRING>) -> bool {
    format.and_then(|f| v.Contains(&f)).unwrap_or(false)
}

/// The image of a history item scaled down to fit `mw` x `mh`, drawn over `bg`.
unsafe fn thumbnail(v: &DataPackageView, mw: i32, mh: i32, bg: u32) -> Option<Thumb> {
    let s = v.GetBitmapAsync().ok()?.join().ok()?.OpenReadAsync().ok()?.join().ok()?;
    let n = u32::try_from(s.Size().ok()?).ok().filter(|n| (1..=400 << 20).contains(n))?;
    let buf = s.ReadAsync(&Buffer::Create(n).ok()?, n, InputStreamOptions::None).ok()?.join().ok()?;
    let mut bytes = vec![0u8; buf.Length().ok()? as usize];
    DataReader::FromBuffer(&buf).ok()?.ReadBytes(&mut bytes).ok()?;
    let stream = SHCreateMemStream(bytes.as_ptr(), bytes.len() as u32);
    if stream.is_null() {
        return None;
    }
    let mut img: *mut GpBitmap = null_mut();
    let ok = GdipCreateBitmapFromStream(stream, &mut img) == 0 && !img.is_null();
    let t = if ok { scaled(img, mw, mh, bg) } else { None };
    if ok {
        GdipDisposeImage(img as _);
    }
    drop(<windows::core::IUnknown as windows::core::Interface>::from_raw(stream));
    t
}

/// The size of a `w` x `h` image made to fit `mw` x `mh`; small ones keep their size.
fn fit(w: i32, h: i32, mw: i32, mh: i32) -> (i32, i32) {
    let k = (mw as f32 / w.max(1) as f32).min(mh as f32 / h.max(1) as f32).min(1.0);
    (((w as f32 * k).round() as i32).max(1), ((h as f32 * k).round() as i32).max(1))
}

unsafe fn scaled(img: *mut GpBitmap, mw: i32, mh: i32, bg: u32) -> Option<Thumb> {
    let (mut iw, mut ih) = (0u32, 0u32);
    GdipGetImageWidth(img as _, &mut iw);
    GdipGetImageHeight(img as _, &mut ih);
    if iw == 0 || ih == 0 {
        return None;
    }
    let (w, h) = fit(iw as i32, ih as i32, mw, mh);
    let dc = CreateCompatibleDC(null_mut());
    let (bmp, _) = back_buffer(dc, w, h, true);
    if bmp.is_null() {
        DeleteDC(dc);
        return None;
    }
    let old = SelectObject(dc, bmp);
    fill(dc, RECT { left: 0, top: 0, right: w, bottom: h }, bg, 0);
    let mut g: *mut GpGraphics = null_mut();
    if GdipCreateFromHDC(dc, &mut g) == 0 && !g.is_null() {
        GdipSetInterpolationMode(g, InterpolationModeHighQualityBicubic);
        GdipSetPixelOffsetMode(g, PixelOffsetModeHalf);
        GdipDrawImageRectI(g, img as _, 0, 0, w, h);
        GdipDeleteGraphics(g);
    }
    SelectObject(dc, old);
    DeleteDC(dc);
    Some(Thumb { bmp: bmp as isize, w, h })
}

/// Reads the history on its own thread: the list first, then the images one by one. `first` runs before (delete, clear).
unsafe fn read(first: impl FnOnce() + Send + 'static) {
    let n = READING.get().wrapping_add(1);
    READING.set(n);
    let wnd = WND.get() as usize;
    let have: Vec<String> = ENTRIES.with_borrow(|e| e.iter().filter(|e| matches!(e.body, Body::Image(Some(_)))).map(|e| e.id.clone()).collect());
    let (mw, mh, bg) = (sc(W - 2 * PAD - 2 * IN), sc(IMG_H), card());
    std::thread::spawn(move || unsafe {
        com();
        first();
        let post = |news: News| {
            INBOX.lock().unwrap().push((n, news));
            PostMessageW(wnd as HWND, NEWS, 0, 0);
        };
        let Ok(items) = history() else { return post(News::Unavailable) };
        let (mut list, mut images) = (vec![], vec![]);
        for item in items {
            let (Ok(id), Ok(v)) = (item.Id(), item.Content()) else { continue };
            let id = id.to_string();
            let body = if has(&v, StandardDataFormats::Bitmap()) {
                if !have.contains(&id) {
                    images.push((id.clone(), v));
                }
                Body::Image(None)
            } else if has(&v, StandardDataFormats::Text()) {
                let Ok(s) = v.GetTextAsync().and_then(|a| a.join()) else { continue };
                Body::Text(excerpt(&s.to_string()))
            } else {
                continue;
            };
            list.push(Entry { id, item: Some(item), body });
        }
        post(News::List(list));
        for (id, v) in images {
            if let Some(t) = thumbnail(&v, mw, mh, bg) {
                post(News::Thumb(id, t));
            }
        }
    });
}

/// Puts the new list in place; images already read move over to it.
fn merge(old: &mut Vec<Entry>, mut new: Vec<Entry>) {
    for e in new.iter_mut().filter(|e| matches!(e.body, Body::Image(None))) {
        if let Some(o) = old.iter_mut().find(|o| o.id == e.id) {
            std::mem::swap(&mut e.body, &mut o.body);
        }
    }
    *old = new;
}

fn own_texts() -> Vec<Entry> {
    hist::texts().into_iter().enumerate().map(|(i, s)| Entry { id: format!("own{i}"), item: None, body: Body::Text(s) }).collect()
}

unsafe fn take_news(hw: HWND) {
    let news: Vec<(u32, News)> = std::mem::take(&mut *INBOX.lock().unwrap());
    for (n, news) in news {
        if n != READING.get() {
            continue; // of a reading that a newer one replaced
        }
        match news {
            News::List(v) => {
                LOADED.set(true);
                ENTRIES.with_borrow_mut(|e| merge(e, v));
            }
            News::Thumb(id, t) => ENTRIES.with_borrow_mut(|e| {
                if let Some(e) = e.iter_mut().find(|e| e.id == id) {
                    e.body = Body::Image(Some(t));
                }
            }),
            News::Unavailable => {
                LOADED.set(true);
                ENTRIES.set(own_texts());
            }
        }
    }
    measure();
    InvalidateRect(hw, null(), 0);
}

/// `topbar --clipboard-check`: whether this process may read the history, and how many entries of each kind it finds.
/// Never their contents.
pub(crate) unsafe fn check() -> String {
    com();
    let items = match history() {
        Ok(v) => v,
        Err(e) => return e,
    };
    let views: Vec<DataPackageView> = items.iter().filter_map(|i| i.Content().ok()).collect();
    let images: Vec<_> = views.iter().filter(|v| has(v, StandardDataFormats::Bitmap())).collect();
    let drawn = images.iter().filter(|v| thumbnail(v, 300, 92, 0).is_some()).count();
    let texts = views.iter().filter(|v| has(v, StandardDataFormats::Text())).count();
    format!("items {} texts {texts} images {} drawn {drawn}", items.len(), images.len())
}

// ---------- layout ----------

unsafe fn font(px: i32, weight: i32) -> HFONT {
    CreateFontW(-sc(px), 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, wide(ui_face()).as_ptr())
}

const WRAP: u32 = DT_WORDBREAK | DT_EDITCONTROL | DT_NOPREFIX | DT_END_ELLIPSIS;

/// The cards' heights for the current entries.
unsafe fn measure() {
    let dc = CreateCompatibleDC(null_mut());
    let f = font(13, 400);
    let old = SelectObject(dc, f);
    let mut tm: TEXTMETRICW = zeroed();
    GetTextMetricsW(dc, &mut tm);
    let v = ENTRIES.with_borrow(|e| {
        e.iter()
            .map(|e| match &e.body {
                Body::Image(t) => t.as_ref().map_or(sc(72), |t| t.h.max(sc(24))) + 2 * sc(IN),
                Body::Text(s) => {
                    let mut r = RECT { left: 0, top: 0, right: sc(W - 2 * PAD - 2 * IN - 20), bottom: 0 };
                    DrawTextW(dc, wide(s).as_ptr(), -1, &mut r, (WRAP & !DT_END_ELLIPSIS) | DT_CALCRECT);
                    r.bottom.clamp(tm.tmHeight, tm.tmHeight * LINES) + 2 * sc(IN)
                }
            })
            .collect()
    });
    SelectObject(dc, old);
    DeleteObject(f);
    DeleteDC(dc);
    HEIGHTS.set(v);
    let n = ENTRIES.with_borrow(|e| e.len());
    SEL.set(SEL.get().min(n.saturating_sub(1)));
    scroll_to(SCROLL.get());
}

unsafe fn client() -> RECT {
    let mut r: RECT = zeroed();
    GetClientRect(WND.get(), &mut r);
    r
}

/// (the part of the panel the list shows through, the height of all cards)
unsafe fn view() -> (RECT, i32) {
    let c = client();
    let all = HEIGHTS.with_borrow(|h| h.iter().map(|h| h + sc(GAP)).sum::<i32>() - sc(GAP)).max(0);
    (RECT { left: sc(PAD), top: sc(HEAD), right: c.right - sc(PAD), bottom: c.bottom - sc(PAD) }, all)
}

unsafe fn scroll_to(y: i32) {
    let (v, all) = view();
    SCROLL.set(y.min(all - (v.bottom - v.top)).max(0));
}

/// Card `i` where it is on the panel now.
unsafe fn card_rect(i: usize) -> RECT {
    let (v, _) = view();
    HEIGHTS.with_borrow(|h| {
        let top = v.top - SCROLL.get() + h.iter().take(i).map(|h| h + sc(GAP)).sum::<i32>();
        RECT { left: v.left, top, right: v.right, bottom: top + h.get(i).copied().unwrap_or(0) }
    })
}

unsafe fn show_card(i: usize) {
    let ((v, _), r) = (view(), card_rect(i));
    if r.top < v.top {
        scroll_to(SCROLL.get() - (v.top - r.top));
    } else if r.bottom > v.bottom {
        scroll_to(SCROLL.get() + (r.bottom - v.bottom));
    }
}

fn delete_rect(c: &RECT) -> RECT {
    RECT { left: c.right - sc(32), top: c.top + sc(6), right: c.right - sc(6), bottom: c.top + sc(32) }
}

unsafe fn clear_rect() -> RECT {
    let c = client();
    RECT { left: c.right - sc(PAD + 78), top: sc(12), right: c.right - sc(PAD), bottom: sc(40) }
}

unsafe fn hit(x: i32, y: i32) -> Hit {
    let inside = |r: &RECT| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
    let n = HEIGHTS.with_borrow(|h| h.len());
    if n > 0 && inside(&clear_rect()) {
        return Hit::Clear;
    }
    if !inside(&view().0) {
        return Hit::None;
    }
    match (0..n).find(|&i| inside(&card_rect(i))) {
        Some(i) if inside(&delete_rect(&card_rect(i))) => Hit::Delete(i),
        Some(i) => Hit::Item(i),
        None => Hit::None,
    }
}

// ---------- drawing ----------

unsafe fn paint(hw: HWND) {
    let mut ps: PAINTSTRUCT = zeroed();
    let wdc = BeginPaint(hw, &mut ps);
    let c = client();
    let (dc, bmp) = (CreateCompatibleDC(wdc), CreateCompatibleBitmap(wdc, c.right, c.bottom));
    let old = SelectObject(dc, bmp);
    SetBkMode(dc, TRANSPARENT as i32);
    let (f_txt, f_title, f_btn) = (font(13, 400), font(15, 600), font(12, 400));
    let f_x = CreateFontW(-sc(10), 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, wide(winrust_common::style::icon_face()).as_ptr());
    let of = SelectObject(dc, f_title);
    fill(dc, c, pal().bg, 0);
    text(dc, t!("Буфер обмена", "Clipboard"), RECT { left: sc(PAD + 4), top: sc(10), right: c.right, bottom: sc(42) }, pal().text, DT_LEFT);
    let n = HEIGHTS.with_borrow(|h| h.len());
    let over = OVER.get();
    if n > 0 {
        let r = clear_rect();
        fill(dc, r, if over == Hit::Clear { mix(card(), pal().text, 0.1) } else { card() }, sc(10));
        SelectObject(dc, f_btn);
        text(dc, t!("Очистить всё", "Clear all", ja: "すべてクリア", pt: "Limpar tudo", zh: "全部清除", es: "Borrar todo", de: "Alle löschen", fr: "Tout effacer", tr: "Hepsini temizle", tw: "全部清除"), r, pal().text, DT_CENTER);
    }
    let (v, all) = view();
    SelectObject(dc, f_txt);
    if n == 0 {
        let s = if LOADED.get() { t!("Здесь пока пусто: скопируйте текст или картинку", "Nothing here yet. Copy some text or an image.") } else { "" };
        text(dc, s, v, pal().dim, DT_CENTER);
    }
    let saved = SaveDC(dc);
    IntersectClipRect(dc, 0, v.top, c.right, v.bottom);
    let mem = CreateCompatibleDC(dc);
    ENTRIES.with_borrow(|entries| {
        for (i, e) in entries.iter().enumerate() {
            let r = card_rect(i);
            if r.bottom <= v.top || r.top >= v.bottom {
                continue;
            }
            let hot = matches!(over, Hit::Item(k) | Hit::Delete(k) if k == i);
            let base = if hot { mix(card(), pal().text, 0.06) } else { card() };
            if SEL.get() == i {
                fill(dc, r, pal().accent, sc(14));
                fill(dc, RECT { left: r.left + sc(2), top: r.top + sc(2), right: r.right - sc(2), bottom: r.bottom - sc(2) }, base, sc(11));
            } else {
                fill(dc, r, mix(base, pal().text, 0.07), sc(14));
                fill(dc, RECT { left: r.left + 1, top: r.top + 1, right: r.right - 1, bottom: r.bottom - 1 }, base, sc(13));
            }
            match &e.body {
                Body::Text(s) => {
                    let mut tr = RECT { left: r.left + sc(IN), top: r.top + sc(IN), right: r.right - sc(IN + 20), bottom: r.bottom - sc(IN) };
                    SelectObject(dc, f_txt);
                    SetTextColor(dc, pal().text);
                    DrawTextW(dc, wide(s).as_ptr(), -1, &mut tr, WRAP);
                }
                Body::Image(Some(t)) => {
                    let o = SelectObject(mem, t.bmp as _);
                    BitBlt(dc, (r.left + r.right - t.w) / 2, (r.top + r.bottom - t.h) / 2, t.w, t.h, mem, 0, 0, SRCCOPY);
                    SelectObject(mem, o);
                }
                Body::Image(None) => {
                    SelectObject(dc, f_txt);
                    text(dc, t!("Картинка…", "Image…"), r, pal().dim, DT_CENTER);
                }
            }
            if hot {
                let d = delete_rect(&r);
                fill(dc, d, if over == Hit::Delete(i) { mix(base, pal().text, 0.18) } else { mix(base, pal().text, 0.06) }, sc(10));
                SelectObject(dc, f_x);
                text(dc, "\u{E711}", d, pal().text, DT_CENTER);
            }
        }
    });
    DeleteDC(mem);
    RestoreDC(dc, saved);
    let room = v.bottom - v.top;
    if all > room {
        let len = (room * room / all).max(sc(28));
        let top = v.top + (room - len) * SCROLL.get() / (all - room);
        fill(dc, RECT { left: c.right - sc(7), top, right: c.right - sc(4), bottom: top + len }, mix(pal().bg, pal().text, 0.35), sc(3));
    }
    BitBlt(wdc, 0, 0, c.right, c.bottom, dc, 0, 0, SRCCOPY);
    SelectObject(dc, of);
    SelectObject(dc, old);
    for f in [f_txt, f_title, f_btn, f_x] {
        DeleteObject(f);
    }
    DeleteObject(bmp);
    DeleteDC(dc);
    EndPaint(hw, &ps);
}

// ---------- opening, picking ----------

pub(crate) unsafe fn is_open() -> bool {
    !WND.get().is_null() && IsWindowVisible(WND.get()) != 0
}

unsafe fn close() {
    KillTimer(WND.get(), 1);
    ShowWindow(WND.get(), SW_HIDE);
}

/// Something was copied while the panel is open.
pub(crate) unsafe fn changed() {
    if is_open() && !SAMPLES.get() {
        read(|| {});
    }
}

/// Where the typing goes in `target`, in screen px, when the app tells Windows (many browsers and editors do not).
unsafe fn caret(target: HWND) -> Option<RECT> {
    let mut g: GUITHREADINFO = zeroed();
    g.cbSize = size_of::<GUITHREADINFO>() as u32;
    if GetGUIThreadInfo(GetWindowThreadProcessId(target, null_mut()), &mut g) == 0 || g.hwndCaret.is_null() || g.rcCaret.bottom <= g.rcCaret.top {
        return None;
    }
    let mut p = POINT { x: g.rcCaret.left, y: g.rcCaret.top };
    ClientToScreen(g.hwndCaret, &mut p);
    Some(RECT { left: p.x, top: p.y, right: p.x, bottom: p.y + g.rcCaret.bottom - g.rcCaret.top })
}

/// The panel's corner for a `w` x `h` panel: under the caret (above it without room), else by the bar in the middle.
fn place(caret: Option<RECT>, work: RECT, w: i32, h: i32, gap: i32, top: bool) -> (i32, i32) {
    let inside = |c: &RECT| c.left >= work.left && c.left < work.right && c.top >= work.top && c.bottom <= work.bottom;
    let (x, y) = match caret.filter(inside) {
        Some(c) if c.bottom + gap + h <= work.bottom => (c.left, c.bottom + gap),
        Some(c) if c.top - gap - h >= work.top => (c.left, c.top - gap - h),
        Some(c) => (c.left + 3 * gap, work.bottom - gap - h),
        None => ((work.left + work.right - w) / 2, if top { work.top + gap } else { work.bottom - gap - h }),
    };
    (x.min(work.right - gap - w).max(work.left + gap), y.min(work.bottom - gap - h).max(work.top + gap))
}

/// Win+V: opens the panel, or closes it.
pub(crate) unsafe fn toggle() {
    if is_open() {
        force_fg(TARGET.get());
        return close();
    }
    fly::close_now();
    if WND.get().is_null() || IsWindow(WND.get()) == 0 {
        let (hi, class) = (GetModuleHandleW(null()), wide("topbar_clipboard"));
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: hi, hCursor: LoadCursorW(null_mut(), IDC_ARROW), lpszClassName: class.as_ptr(), ..zeroed() });
        let hw = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED, class.as_ptr(), null(), WS_POPUP, 0, 0, 1, 1, null_mut(), null_mut(), hi, null());
        if hw.is_null() {
            return;
        }
        let round = 2i32; // DWMWCP_ROUND: smooth corners and a shadow on Windows 11
        DwmSetWindowAttribute(hw, 33, &round as *const i32 as _, 4);
        WND.set(hw);
    }
    let (hw, target) = (WND.get(), GetForegroundWindow());
    TARGET.set(target);
    let mut mi: MONITORINFO = zeroed();
    mi.cbSize = size_of::<MONITORINFO>() as u32;
    GetMonitorInfoW(MonitorFromWindow(target, MONITOR_DEFAULTTOPRIMARY), &mut mi);
    let (w, h) = (sc(W), sc(H).min(mi.rcWork.bottom - mi.rcWork.top - sc(16)));
    let (x, y) = place(if target.is_null() { None } else { caret(target) }, mi.rcWork, w, h, sc(8), at_top());
    OPENED.set((now_ms(), x, y));
    SCROLL.set(0);
    SEL.set(0);
    OVER.set(Hit::None);
    let line = mix(pal().bg, pal().text, 0.16);
    DwmSetWindowAttribute(hw, 34, &line as *const u32 as _, 4); // the edge
    SetLayeredWindowAttributes(hw, 0, 0, LWA_ALPHA); // the timer fades it in
    SetWindowPos(hw, HWND_TOPMOST, x, y + sc(10), w, h, SWP_SHOWWINDOW);
    if SAMPLES.get() {
        samples();
    } else {
        read(|| {});
    }
    measure();
    InvalidateRect(hw, null(), 0);
    SetTimer(hw, 1, 15, None);
    force_fg(hw);
}

/// Puts entry `i` on the clipboard and pastes it into the window that was in front.
unsafe fn pick(i: usize) {
    let target = TARGET.get();
    let found = ENTRIES.with_borrow(|e| {
        e.get(i).map(|e| {
            let text = if let Body::Text(s) = &e.body { s.clone() } else { String::new() };
            (e.item.clone(), text)
        })
    });
    let Some((item, text)) = found else { return };
    if fly::PREVIEW.load(Relaxed) {
        return;
    }
    if item.is_none() && !hist::set_text(BAR.load(Relaxed) as HWND, &text) {
        return;
    }
    if !target.is_null() {
        force_fg(target); // while the panel is still in front: it may hand the focus on
    }
    close();
    let target = target as usize;
    std::thread::spawn(move || unsafe {
        com();
        if item.is_some_and(|it| Clipboard::SetHistoryItemAsContent(&it).ok() != Some(SetHistoryItemAsContentStatus::Success)) {
            return;
        }
        // never into another window: the keys wait until the right one has the focus, and are dropped otherwise
        for _ in 0..40 {
            if target != 0 && GetForegroundWindow() as usize == target {
                std::thread::sleep(std::time::Duration::from_millis(30));
                return keys(&[VK_CONTROL, b'V' as u16]);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    });
}

unsafe fn delete(i: usize) {
    if i >= ENTRIES.with_borrow(|e| e.len()) || fly::PREVIEW.load(Relaxed) {
        return;
    }
    let e = ENTRIES.with_borrow_mut(|e| e.remove(i));
    if let (None, Body::Text(s)) = (&e.item, &e.body) {
        hist::forget(s);
    }
    measure();
    if let Some(item) = e.item.clone() {
        read(move || _ = Clipboard::DeleteItemFromHistory(&item));
    }
}

unsafe fn clear() {
    if fly::PREVIEW.load(Relaxed) {
        return;
    }
    ENTRIES.set(Vec::new());
    measure();
    hist::clear();
    read(|| _ = Clipboard::ClearHistory()); // entries pinned in Windows' own panel stay, as they do there
}

unsafe extern "system" fn proc(hw: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let (x, y) = ((lp & 0xffff) as i16 as i32, (lp >> 16 & 0xffff) as i16 as i32);
    match msg {
        winrust_common::fg::WM_FORCE => winrust_common::fg::take_foreground(hw),
        NEWS => take_news(hw),
        WM_PAINT => paint(hw),
        WM_ERASEBKGND => return 1,
        WM_ACTIVATE if wp & 0xffff == 0 && !fly::PREVIEW.load(Relaxed) => close(),
        WM_TIMER => {
            let (t0, x, y) = OPENED.get();
            let t = (now_ms().saturating_sub(t0) as f32 / 160.0).min(1.0);
            let p = 1.0 - (1.0 - t).powi(3);
            SetLayeredWindowAttributes(hw, 0, (p * 255.0) as u8, LWA_ALPHA);
            SetWindowPos(hw, null_mut(), x, y + ((1.0 - p) * sc(10) as f32) as i32, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            if t >= 1.0 {
                KillTimer(hw, 1);
            }
        }
        WM_MOUSEMOVE => {
            let mut tme = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: hw, dwHoverTime: 0 };
            TrackMouseEvent(&mut tme);
            let h = hit(x, y);
            if OVER.replace(h) != h {
                InvalidateRect(hw, null(), 0);
            }
        }
        WM_MOUSELEAVE => {
            OVER.set(Hit::None);
            InvalidateRect(hw, null(), 0);
        }
        WM_MOUSEWHEEL => {
            scroll_to(SCROLL.get() - (wp >> 16) as i16 as i32 * sc(96) / 120);
            OVER.set(Hit::None);
            InvalidateRect(hw, null(), 0);
        }
        WM_LBUTTONUP => {
            match hit(x, y) {
                Hit::Item(i) => pick(i),
                Hit::Delete(i) => delete(i),
                Hit::Clear => clear(),
                Hit::None => {}
            }
            InvalidateRect(hw, null(), 0);
        }
        WM_KEYDOWN => {
            let last = ENTRIES.with_borrow(|e| e.len()).saturating_sub(1);
            match wp as u16 {
                VK_ESCAPE => {
                    force_fg(TARGET.get());
                    close();
                }
                VK_RETURN => pick(SEL.get()),
                VK_DELETE => delete(SEL.get()),
                VK_DOWN => SEL.set((SEL.get() + 1).min(last)),
                VK_UP => SEL.set(SEL.get().saturating_sub(1)),
                VK_HOME => SEL.set(0),
                VK_END => SEL.set(last),
                _ => return 0,
            }
            show_card(SEL.get());
            InvalidateRect(hw, null(), 0);
        }
        _ => return DefWindowProcW(hw, msg, wp, lp),
    }
    0
}

/// `topbar --preview clipboard`: made-up entries, nothing of the real clipboard.
unsafe fn samples() {
    let text = |s: &str| Entry { id: s.into(), item: None, body: Body::Text(excerpt(s)) };
    let image = |id: &str, w: i32, h: i32, a: u32, b: u32| {
        let dc = CreateCompatibleDC(null_mut());
        let (w, h) = fit(w, h, sc(W - 2 * PAD - 2 * IN), sc(IMG_H));
        let (bmp, _) = back_buffer(dc, w, h, true);
        let old = SelectObject(dc, bmp);
        fill(dc, RECT { left: 0, top: 0, right: w, bottom: h }, a, 0);
        fill(dc, RECT { left: w / 4, top: h / 4, right: w * 3 / 4, bottom: h * 3 / 4 }, b, sc(20));
        SelectObject(dc, old);
        DeleteDC(dc);
        Entry { id: id.into(), item: None, body: Body::Image(Some(Thumb { bmp: bmp as isize, w, h })) }
    };
    LOADED.set(true);
    ENTRIES.set(vec![
        text("A short line"),
        image("wide", 1600, 500, rgb(40, 90, 160), rgb(240, 200, 90)),
        text("A longer paragraph that has to wrap over several lines of the card, and is cut with an ellipsis once it takes more than the four lines a card shows, which this sentence makes sure of by going on for quite a while longer than it needs to, really."),
        text("https://example.com/a/very/long/address/without/any/spaces/that/still/has/to/break/somewhere?query=abcdefghijklmnopqrstuvwxyz0123456789"),
        image("tall", 300, 900, rgb(60, 60, 60), rgb(220, 90, 90)),
        text("fn main() {\n\tprintln!(\"code keeps its lines\");\n}"),
        Entry { id: "loading".into(), item: None, body: Body::Image(None) },
        text("The last one"),
    ]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn images_keep_their_proportions_and_small_ones_their_size() {
        assert_eq!(fit(1600, 500, 320, 90), (288, 90));
        assert_eq!(fit(4000, 100, 320, 90), (320, 8));
        assert_eq!(fit(50, 40, 320, 90), (50, 40));
        assert_eq!(fit(1, 9000, 320, 90), (1, 90));
    }

    #[test]
    fn the_panel_stays_on_the_screen() {
        let work = RECT { left: 1920, top: -357, right: 4480, bottom: 1035 };
        let at = |x, y| Some(RECT { left: x, top: y, right: x, bottom: y + 20 });
        assert_eq!(place(at(2000, 0), work, 360, 480, 8, false), (2000, 28));
        assert_eq!(place(at(2000, 900), work, 360, 480, 8, false), (2000, 412)); // no room below: above the line
        assert_eq!(place(at(4470, 0), work, 360, 480, 8, false), (4112, 28));
        assert_eq!(place(None, work, 360, 480, 8, false), (3020, 547));
        assert_eq!(place(at(0, 0), work, 360, 480, 8, false), (3020, 547)); // a caret on another monitor is not used
        assert_eq!(place(None, work, 360, 480, 8, true).1, -349);
    }

    #[test]
    fn a_new_list_keeps_the_images_already_read() {
        let e = |id: &str, body| Entry { id: id.into(), item: None, body };
        let mut old = vec![e("a", Body::Image(Some(Thumb { bmp: 0, w: 7, h: 5 }))), e("b", Body::Text("b".into()))];
        merge(&mut old, vec![e("c", Body::Image(None)), e("a", Body::Image(None))]);
        assert_eq!(old.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["c", "a"]);
        assert!(matches!(&old[0].body, Body::Image(None)));
        assert!(matches!(&old[1].body, Body::Image(Some(t)) if t.w == 7));
    }

    #[test]
    fn excerpts_are_trimmed_and_bounded() {
        assert_eq!(excerpt("\r\n  a\r\n\tb  \n"), "a\n    b");
        assert_eq!(excerpt(&"й".repeat(5000)).chars().count(), 600);
    }
}
