//! The menu next to every page.

use gpui_kit::{
    AnyElement, Context, FocusHandle, IntoElement, Role, SharedString, TestSupportExt,
    assets::IconName,
    component::{ActiveTheme, Icon, StyledExt},
    div,
    prelude::*,
    px, transparent_black,
};

use crate::{
    ui,
    updates::Updates,
    workspace::{Destination, Page, Workspace},
};

pub const MENU_WIDTH: f32 = 184.;
/// How many items there are.
pub const MENU: usize = 6;

impl Workspace {
    pub(crate) fn menu(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let on = |page: fn(&Page) -> bool| page(&self.page);
        let hosts =
            on(|page| matches!(page, Page::Hosts | Page::Host { .. } | Page::Import { .. }));
        let snippets = |page: &Page| {
            matches!(
                page,
                Page::Snippets { .. } | Page::Snippet { .. } | Page::Run(_)
            )
        };
        let snippets = on(snippets);
        let keys = on(|page| matches!(page, Page::Keys { .. }));
        let settings = on(|page| matches!(page, Page::Settings { .. }));
        let item = |at: usize, id, label: &str, icon, shown, to| {
            let label = SharedString::new(label);
            self.menu_item(&self.menu[at], id, label, icon, shown, to, cx)
        };
        let update = Updates::of(cx).read(cx).label().map(|label| {
            let icon = IconName::Download;
            item(5, "update", &label, icon, false, Destination::Update)
        });
        div()
            .id("menu-pages")
            .role(Role::Navigation)
            .aria_label("Pages")
            .v_flex()
            .flex_none()
            .w(px(MENU_WIDTH))
            .h_full()
            .p_3()
            .gap_1()
            .bg(cx.theme().sidebar)
            .child(item(
                0,
                "to-hosts",
                "Hosts",
                IconName::Server,
                hosts,
                Destination::Hosts,
            ))
            .child(item(
                1,
                "snippets",
                "Snippets",
                IconName::Code,
                snippets,
                Destination::Snippets,
            ))
            .child(item(
                2,
                "keys",
                "Keys",
                IconName::KeyRound,
                keys,
                Destination::Keys,
            ))
            .child(item(
                3,
                "settings",
                "Settings",
                IconName::Settings,
                settings,
                Destination::Settings,
            ))
            .child(div().flex_1())
            .children(update)
            .child(item(
                4,
                "lock",
                "Lock",
                IconName::Lock,
                false,
                Destination::Lock,
            ))
    }

    #[expect(clippy::too_many_arguments)]
    fn menu_item(
        &self,
        focus: &FocusHandle,
        id: &'static str,
        label: SharedString,
        icon: IconName,
        shown: bool,
        to: Destination,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let ring = theme.ring;
        div()
            .id(id)
            .role(Role::Button)
            .test_support()
            .aria_label(label.clone())
            .aria_selected(shown)
            .track_focus(focus)
            .flex()
            .flex_none()
            .items_center()
            .gap_3()
            .h(px(36.))
            .px_3()
            .rounded(theme.radius)
            .border_1()
            .border_color(transparent_black())
            .focus_visible(move |item| item.border_color(ring))
            .text_sm()
            .when(shown, |item| item.font_medium())
            .map(|item| ui::choice(item, shown, cx))
            .on_click(cx.listener(move |this, _, window, cx| this.leave_for(to, window, cx)))
            .child(Icon::new(icon).size(px(18.)).flex_none())
            .child(label)
            .into_any_element()
    }
}
