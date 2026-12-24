//! The real page for `conversation.rs`: UI Automation elements as `Node`.
//! Only used on a UIA worker thread (`windows.rs`).

use super::conversation::{
    clean, read_recipe, read_zone, Conversation, Kind, Limits, Me, Node, Page, Recipe, Rect,
};
use windows::core::Interface;
use windows::Win32::UI::Accessibility::*;

#[derive(Clone)]
pub struct Element {
    a: IUIAutomation,
    walker: IUIAutomationTreeWalker,
    el: IUIAutomationElement,
}

impl Element {
    fn at(&self, el: windows::core::Result<IUIAutomationElement>) -> Option<Self> {
        el.ok().map(|el| Self { el, ..self.clone() })
    }
}

fn text(r: windows::core::Result<windows::core::BSTR>) -> String {
    r.map(|b| b.to_string()).unwrap_or_default()
}

// SAFETY, for every call below: plain queries on live COM interfaces, on the
// worker thread that made them.
impl Node for Element {
    fn kind(&self) -> Kind {
        #[allow(non_upper_case_globals)]
        let kind = match unsafe { self.el.CurrentControlType() }.unwrap_or_default() {
            UIA_TextControlTypeId => Kind::Text,
            UIA_HyperlinkControlTypeId => Kind::Link,
            UIA_ListItemControlTypeId => Kind::ListItem,
            // Chrome gives the cells of a table and of a grid the same role. A
            // grid's can be selected: a list to pick from, as Gmail's inbox,
            // where each row is another conversation.
            UIA_DataItemControlTypeId if self.role() == "row" => Kind::Row,
            UIA_DataItemControlTypeId => {
                let picked = unsafe {
                    self.el
                        .GetCurrentPropertyValue(UIA_IsSelectionItemPatternAvailablePropertyId)
                };
                match picked.and_then(|v| bool::try_from(&v)) {
                    Ok(false) => Kind::Cell,
                    _ => Kind::Group,
                }
            }
            UIA_EditControlTypeId | UIA_ComboBoxControlTypeId => Kind::Edit,
            UIA_DocumentControlTypeId => return Kind::Document,
            UIA_ButtonControlTypeId
            | UIA_SplitButtonControlTypeId
            | UIA_CheckBoxControlTypeId
            | UIA_ImageControlTypeId
            | UIA_SeparatorControlTypeId => Kind::Button,
            UIA_MenuControlTypeId
            | UIA_MenuBarControlTypeId
            | UIA_MenuItemControlTypeId
            | UIA_ToolBarControlTypeId
            | UIA_TabControlTypeId
            | UIA_StatusBarControlTypeId
            | UIA_TitleBarControlTypeId => return Kind::Chrome,
            UIA_WindowControlTypeId => return Kind::Dialog,
            _ => Kind::Group,
        };
        if kind != Kind::Group {
            return kind;
        }
        let landmark = self
            .el
            .cast::<IUIAutomationElement5>()
            .and_then(|e| unsafe { e.CurrentLandmarkType() })
            .map_or(0, |l| l.0);
        if landmark == UIA_NavigationLandmarkTypeId.0 {
            return Kind::Chrome;
        }
        match self.role().as_str() {
            "dialog" | "alertdialog" => Kind::Dialog,
            "navigation" => Kind::Chrome,
            _ => Kind::Group,
        }
    }
    fn name(&self) -> String {
        text(unsafe { self.el.CurrentName() })
    }
    fn automation_id(&self) -> String {
        text(unsafe { self.el.CurrentAutomationId() })
    }
    fn class(&self) -> String {
        text(unsafe { self.el.CurrentClassName() })
    }
    fn role(&self) -> String {
        text(unsafe { self.el.CurrentAriaRole() })
    }
    fn is_password(&self) -> bool {
        // Unknown counts as one: a node that doesn't answer is not read.
        !unsafe { self.el.CurrentIsPassword() }.is_ok_and(|b| !b.as_bool())
    }
    fn parent(&self) -> Option<Self> {
        self.at(unsafe { self.walker.GetParentElement(&self.el) })
    }
    fn first_child(&self) -> Option<Self> {
        self.at(unsafe { self.walker.GetFirstChildElement(&self.el) })
    }
    fn last_child(&self) -> Option<Self> {
        self.at(unsafe { self.walker.GetLastChildElement(&self.el) })
    }
    fn next(&self) -> Option<Self> {
        self.at(unsafe { self.walker.GetNextSiblingElement(&self.el) })
    }
    fn prev(&self) -> Option<Self> {
        self.at(unsafe { self.walker.GetPreviousSiblingElement(&self.el) })
    }
    fn rect(&self) -> Option<Rect> {
        let r = unsafe { self.el.CurrentBoundingRectangle() }.ok()?;
        (r.right > r.left).then_some((r.left, r.top, r.right, r.bottom))
    }
    fn same(&self, other: &Self) -> bool {
        unsafe { self.a.CompareElements(&self.el, &other.el) }.is_ok_and(|b| b.as_bool())
    }
}

/// The conversation around the focused field; the recipe's when it finds one.
pub fn read(
    a: &IUIAutomation,
    focused: &IUIAutomationElement,
    draft: &str,
    recipe: Option<&Recipe>,
    mine: &[String],
    me: &Me,
    limits: &Limits,
) -> Option<Conversation> {
    let field = Element {
        a: a.clone(),
        // SAFETY: a plain getter on a live interface.
        walker: unsafe { a.ControlViewWalker() }.ok()?,
        el: focused.clone(),
    };
    if field.is_password() {
        return None;
    }
    let mut doc = field.parent();
    for _ in 0..80 {
        match &doc {
            Some(d) if d.kind() != Kind::Document => doc = d.parent(),
            _ => break,
        }
    }
    // No field yet: the page itself has the focus.
    let on_page = field.kind() == Kind::Document;
    let doc = if on_page { field.clone() } else { doc? };
    let page = Page {
        doc: &doc,
        field: (!on_page).then_some(&field),
        draft,
    };
    recipe
        .and_then(|r| read_recipe(&page, r, mine, me, limits))
        .or_else(|| read_zone(&page, limits))
        .map(clean)
}

#[cfg(test)]
mod tests {
    use super::super::conversation::{BUILT_IN, LIMITS};
    use super::*;
    use std::time::{Duration, Instant};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED,
    };

    /// How the page's tables name themselves.
    fn roles(field: &Element) {
        fn show(e: &Element) {
            println!("ROLE {:?} [{}] {:?}", e.role(), e.name(), e.kind());
            let mut child = e.first_child();
            while let Some(c) = child {
                show(&c);
                child = c.next();
            }
        }
        show(&field.parent().unwrap());
    }

    /// Real check, on invented pages only: `scripts/uia-desk.py` runs it on a
    /// Windows desktop of its own, with a Chrome of its own.
    #[test]
    #[ignore]
    fn reads_the_page_on_this_desktop() {
        let app = std::env::var("UIA_APP").unwrap();
        // SAFETY: COM is initialized on this thread before any UIA call.
        let a: IUIAutomation = unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).unwrap();
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).unwrap()
        };
        let recipe = BUILT_IN.recipes.iter().find(|r| r.app == app);
        let me = Me {
            user_name: "Ada Lovelace".into(),
            title: "Zorblax - ada@example.com - Gmail".into(),
        };
        let until = Instant::now() + Duration::from_secs(25);
        loop {
            // A desktop nobody looks at has no focus: the field is told by its id.
            // SAFETY: plain queries on live interfaces.
            let ready = unsafe {
                let id = windows::core::BSTR::from("field").into();
                let is_field = a.CreatePropertyCondition(UIA_AutomationIdPropertyId, &id);
                a.GetRootElement()
                    .and_then(|root| root.FindFirst(TreeScope_Descendants, &is_field.unwrap()))
                    .ok()
            };
            if let Some(field) = ready {
                let started = Instant::now();
                let root = unsafe { super::super::windows::root_window(&a, &field) };
                println!("ROOT {root:?} in {:?}", started.elapsed());
                assert!(root.is_some());
                let started = Instant::now();
                let site = unsafe { super::super::windows::page_site(&a, &field) };
                println!("SITE {site:?} in {:?}", started.elapsed());
                assert_eq!(site, std::env::var("UIA_SITE").ok());
                if std::env::var("UIA_ROLES").is_ok() {
                    roles(&Element {
                        a: a.clone(),
                        walker: unsafe { a.ControlViewWalker() }.unwrap(),
                        el: field.clone(),
                    });
                }
                for _ in 0..2 {
                    let started = Instant::now();
                    let c = read(&a, &field, "", recipe, &BUILT_IN.mine, &me, &LIMITS);
                    println!("READ {:?}\n{c:#?}", started.elapsed());
                    let said: Vec<_> = c.unwrap().messages.into_iter().map(|m| m.text).collect();
                    let said = said.join("\n");
                    assert!(
                        said.contains("jeudi") && !said.contains("confidentiel"),
                        "{said}"
                    );
                }
                return;
            }
            assert!(Instant::now() < until, "the field never showed up");
            std::thread::sleep(Duration::from_millis(300));
        }
    }
}
