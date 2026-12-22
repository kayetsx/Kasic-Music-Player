//! Google's own sign-in page inside the window. Once it lands on YouTube Music, its cookies are the sign-in.
use crate::{account, store};
use eframe::egui::Rect;
use std::{cell::Cell, rc::Rc};
use wry::{PageLoadEvent, WebContext, WebView, WebViewBuilder, dpi::{LogicalPosition, LogicalSize}, raw_window_handle::HasWindowHandle};

const MUSIC: &str = "https://music.youtube.com";

pub struct SignIn { web: WebView, landed: Rc<Cell<bool>>, area: Rect, _context: WebContext }

fn bounds(r: Rect) -> wry::Rect {
    wry::Rect { position: LogicalPosition::new(r.left() as f64, r.top() as f64).into(), size: LogicalSize::new(r.width() as f64, r.height() as f64).into() }
}

impl SignIn {
    pub fn open(window: &impl HasWindowHandle, area: Rect) -> Result<Self, String> {
        let landed = Rc::new(Cell::new(false));
        let seen = landed.clone();
        let mut context = WebContext::new(Some(store::dir().join("webview")));
        // incognito: nothing of the page stays on disk, the sign-in is kept by account.rs alone
        let web = WebViewBuilder::new_with_web_context(&mut context).with_incognito(true).with_bounds(bounds(area)).with_url(account::LOGIN)
            .with_on_page_load_handler(move |event, url| if matches!(event, PageLoadEvent::Finished) && url.starts_with(&format!("{MUSIC}/")) { seen.set(true) })
            .build_as_child(window).map_err(|e| format!("Windows couldn't open the sign-in page: {e}"))?;
        let _ = web.focus();
        Ok(SignIn { web, landed, area, _context: context })
    }

    pub fn place(&mut self, area: Rect) {
        if area != self.area { self.area = area; let _ = self.web.set_bounds(bounds(area)); }
    }

    /// True once signed in.
    pub fn done(&self) -> bool {
        if !self.landed.take() { return false }
        let cookies = self.web.cookies_for_url(MUSIC).unwrap_or_default();
        account::sign_in(cookies.iter().map(|c| format!("{}={}", c.name(), c.value())).collect::<Vec<_>>().join("; "))
    }
}
