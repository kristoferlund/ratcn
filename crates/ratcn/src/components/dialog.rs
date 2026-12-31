use std::fmt;

use ratatui::{
    layout::{Constraint, Flex, Layout, Position, Rect},
    style::{Color, Modifier, Style},
    text::Line,
    widgets::{Block, Clear, Padding, Paragraph},
};

use crate::color::{TEXT_FLOOR, readable};
use crate::geometry::{is_border, wrapped_height};
use crate::runtime::{
    CellOffset, ChildId, Component, DeclareCtx, DragOptions, DragPhase, Event, EventCtx,
    EventResult, KeyChord, KeyCode, MeasuredComponent, MouseButton, MouseKind, PaintCtx,
    PointerShape, ScopeOptions, TabWrap, clamp_offset, offset_rect,
};
use crate::text_width::{display_width_u16, wrap_to_width};
use crate::theme::resolve_style;
use crate::{BorderStyle, Theme};

type OnOffsetChangeFn<M> = Box<dyn Fn(CellOffset) -> M>;
type OnDismissFn<M> = Box<dyn Fn() -> M>;
const ACTION_SPACING: u16 = 2;
/// Cells of padding inside the border, on every side of the box.
const PADDING: u16 = 1;
/// Cells of chrome on each side of the box: the one-cell border plus
/// [`PADDING`]. `paint_dialog_box` paints exactly this and the layout
/// functions inset by it; deriving both from the same constant is what keeps
/// event hit-testing aligned with what was painted.
const EDGE: u16 = 1 + PADDING;

/// Every color a dialog can paint.
///
/// [`from_theme`](Self::from_theme) provides the standard mapping from a
/// [`Theme`]. Build or modify a style directly when one dialog needs different
/// colors, then pass it through [`Dialog::style`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DialogStyle {
    /// Border color around the dialog box.
    pub border: Color,
    /// Title color in the top border.
    pub title_foreground: Color,
    /// Background color filling the dialog box.
    pub background: Color,
    /// Text color of the description paragraph.
    pub description_foreground: Color,
    /// Which line-drawing characters the border uses. See [`BorderStyle`].
    pub border_style: BorderStyle,
}

impl DialogStyle {
    /// Derive every dialog color from `theme`.
    ///
    /// This is what [`Dialog`] calls when no custom style is configured. Call
    /// it directly when a dialog should start from the active theme and alter
    /// only selected colors.
    #[must_use]
    pub fn from_theme(theme: &Theme) -> Self {
        Self {
            border: theme.ring,
            title_foreground: readable(theme.ring, &[theme.surface], TEXT_FLOOR),
            background: theme.surface,
            description_foreground: theme.muted_foreground,
            border_style: BorderStyle::Rounded,
        }
    }
}

struct DialogDims<'a> {
    title: &'a str,
    description: &'a str,
    width: Option<u16>,
    height: Option<u16>,
    content_height: Option<u16>,
    footer_height: u16,
    footer_width: u16,
}

/// Whether the primary press under way started on the backdrop.
#[derive(Default)]
struct BackdropPress(bool);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct DialogLayout {
    base: Rect,
    box_area: Rect,
    main_area: Rect,
    footer_area: Rect,
}

fn dialog_box_base(area: Rect, dims: &DialogDims<'_>) -> Rect {
    if area.width == 0 || area.height == 0 {
        return Rect::ZERO;
    }

    // Automatic width: a 48-cell floor so short dialogs do not look cramped,
    // widened to fit the title (border corner, gap, and a title space on each
    // side) or the action row, and kept two cells off each screen edge.
    let title_width = display_width_u16(dims.title);
    let automatic_width = 48u16
        .max(title_width.saturating_add(6))
        .max(dims.footer_width.saturating_add(EDGE * 2))
        .min(area.width.saturating_sub(4))
        .max(1);
    let outer_width = dims
        .width
        .map_or(automatic_width, |width| width.max(1).min(area.width));
    let inner_width = outer_width.saturating_sub(EDGE * 2);
    // The footer plus the gap row that separates it from the main area.
    let footer_block = if dims.footer_height > 0 {
        dims.footer_height.saturating_add(1)
    } else {
        0
    };

    // The dialog only ever measures — a stated content height, or a
    // description's wrapped lines. Custom content without a height is
    // rejected at declaration, so there is no branch that guesses.
    let outer_height = dims
        .height
        .map_or_else(
            || {
                dims.content_height
                    .unwrap_or_else(|| wrapped_height(dims.description, inner_width))
                    .saturating_add(footer_block)
                    .saturating_add(EDGE * 2)
                    .max(3)
            },
            |height| height.max(1),
        )
        .min(area.height);

    area.centered(
        Constraint::Length(outer_width),
        Constraint::Length(outer_height),
    )
}

fn dialog_layout(area: Rect, offset: CellOffset, dims: &DialogDims<'_>) -> DialogLayout {
    let base = dialog_box_base(area, dims);
    if base.width == 0 || base.height == 0 {
        return DialogLayout::default();
    }
    let box_area = offset_rect(area, base, offset);
    let inner = Rect {
        x: box_area.x.saturating_add(EDGE),
        y: box_area.y.saturating_add(EDGE),
        width: box_area.width.saturating_sub(EDGE * 2),
        height: box_area.height.saturating_sub(EDGE * 2),
    };
    let (main_area, footer_area) = if dims.footer_height > 0 {
        let [main_area, _gap, footer_area] = Layout::vertical([
            Constraint::Min(0),
            Constraint::Length(1),
            Constraint::Length(dims.footer_height),
        ])
        .areas(inner);
        (main_area, footer_area)
    } else {
        (inner, Rect::ZERO)
    };
    DialogLayout {
        base,
        box_area,
        main_area,
        footer_area,
    }
}

fn paint_dialog_box<S>(ctx: &mut PaintCtx<'_, S>, box_area: Rect, title: &str, style: DialogStyle) {
    if box_area.width == 0 || box_area.height == 0 {
        return;
    }
    ctx.widget(Clear, box_area);
    let mut block = Block::bordered()
        .border_set(style.border_style.to_border_set())
        .border_style(Style::default().fg(style.border))
        .style(Style::default().bg(style.background))
        .padding(Padding::symmetric(PADDING, PADDING));
    if !title.is_empty() {
        block = block.title(
            Line::from(format!(" {title} ")).style(
                Style::default()
                    .fg(style.title_foreground)
                    .add_modifier(Modifier::BOLD),
            ),
        );
    }
    ctx.widget(block, box_area);
}

type StyleFn = Box<dyn Fn(&Theme) -> DialogStyle>;
/// A custom body closure, boxed for storage until the declaration paints it.
type BodyFn<S, M> = Box<dyn FnOnce(&mut DeclareCtx<'_, S, M>)>;
/// One action's declaration, boxed with the component and id it carries.
type ActionFn<S, M> = Box<dyn FnOnce(&mut DeclareCtx<'_, S, M>, Rect)>;

/// What fills the dialog's main area.
///
/// The closure is `FnOnce` and consumed during declaration; the variant records
/// whether the dialog paints a description or its children fill the body.
enum DialogBody<S, M> {
    /// The [`description`](Dialog::description) paragraph, possibly empty.
    Description,
    Content {
        height: u16,
        declare: Option<BodyFn<S, M>>,
    },
}

/// What fills the dialog's footer strip: nothing, a custom closure, or the
/// standard action row. The three are mutually exclusive by construction,
/// which is what the builder conflict assertions enforce.
enum DialogFooter<S, M> {
    None,
    Custom {
        height: u16,
        declare: Option<BodyFn<S, M>>,
    },
    Actions(Vec<ActionSlot<S, M>>),
}

/// One standard action: its measured size, and the declaration that puts it on
/// screen. Its size determines the action row's declaration-time layout.
struct ActionSlot<S, M> {
    declare: Option<ActionFn<S, M>>,
    size: ratatui::layout::Size,
}

impl<S, M> fmt::Debug for DialogBody<S, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Description => f.write_str("Description"),
            Self::Content { height, .. } => write!(f, "Content({height})"),
        }
    }
}

impl<S, M> fmt::Debug for DialogFooter<S, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::None => f.write_str("None"),
            Self::Custom { height, .. } => write!(f, "Custom({height})"),
            Self::Actions(actions) => write!(f, "Actions({})", actions.len()),
        }
    }
}

/// A modal dialog: a centered, bordered box with a [`title`](Dialog::title) in
/// its top border, a main content area (a [`description`](Dialog::description)
/// paragraph, or a custom [`content`](Dialog::content) closure), and a
/// standard [`action`](Dialog::action) row or a custom [`footer`](Dialog::footer).
///
/// # Declaring one
///
/// A `Dialog` is an ordinary [`Component`]. Declare it with
/// [`DeclareCtx::modal`]: that puts it on its own layer, above everything
/// declared before it, and gives it the whole layer's keyboard fallback. Tab
/// cycles inside it, and a key nothing inside handles is absorbed by the
/// layer.
///
/// Wire [`on_dismiss`](Dialog::on_dismiss) and the dialog itself becomes a
/// focus target of last resort, so the dismiss key still lands somewhere when
/// nothing inside is focused. A dialog with no `on_dismiss` is not itself a
/// focus target.
///
/// Opening and closing is the app's. Keep the open dialogs in a
/// [`ModalState`](crate::runtime::ModalState) and bind it with
/// [`Ratcn::modals`](crate::runtime::Ratcn::modals); that also handles saving and
/// restoring the focus the user had before the dialog opened, and closes the
/// gap before the next redraw in which an unbound dialog the app has already
/// closed can still be dismissed or activated a second time.
///
/// # Children
///
/// Anything declared from the [`content`](Dialog::content) or
/// [`footer`](Dialog::footer) callbacks becomes a child of the dialog, sharing
/// its focus, hover, theme, event routing, and layer. Those two callbacks are
/// area overrides, not separate scopes: their children and any
/// [`action`](Dialog::action) buttons all live in one sibling namespace, so ids
/// must be unique across the three.
///
/// Only the painted box participates in pointer routing, so a non-modal
/// dialog does not block controls outside it — unless
/// [`dismiss_on_backdrop`](Dialog::dismiss_on_backdrop) is set, which gives it
/// its whole area.
///
/// Standard actions need no manual measurement or placement:
///
/// ```
/// use ratcn::{Button, Dialog};
///
/// # enum Msg { Cancel, Save }
/// let _dialog: Dialog<(), Msg> = Dialog::new()
///     .title("Delete item")
///     .description("This cannot be undone.")
///     .action("cancel", Button::new("Cancel").secondary().on_press(|| Msg::Cancel))
///     .action("save", Button::new("Save").on_press(|| Msg::Save));
/// ```
pub struct Dialog<S, M> {
    title: String,
    description: String,
    width: Option<u16>,
    height: Option<u16>,
    body: DialogBody<S, M>,
    footer: DialogFooter<S, M>,
    dismiss_key: KeyChord,
    offset: CellOffset,
    on_offset_change: Option<OnOffsetChangeFn<M>>,
    on_dismiss: Option<OnDismissFn<M>>,
    dismiss_on_backdrop: bool,
    tab_wrap: TabWrap,
    style: Option<StyleFn>,
    /// The area the dialog was last declared in; drag offsets are clamped to it.
    paint_area: Rect,
    /// Resolved once during declaration, shared by paint and drag clamping.
    layout: DialogLayout,
}

impl<S: 'static, M: 'static> fmt::Debug for Dialog<S, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Dialog")
            .field("title", &self.title)
            .field("description", &self.description)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("body", &self.body)
            .field("footer", &self.footer)
            .field("dismiss_key", &self.dismiss_key)
            .field("offset", &self.offset)
            .field("on_offset_change", &self.on_offset_change.is_some())
            .field("on_dismiss", &self.on_dismiss.is_some())
            .field("dismiss_on_backdrop", &self.dismiss_on_backdrop)
            .field("tab_wrap", &self.tab_wrap)
            .field("style", &self.style.is_some())
            .field("paint_area", &self.paint_area)
            .field("layout", &self.layout)
            .finish()
    }
}

impl<S: 'static, M: 'static> Dialog<S, M> {
    /// Create an empty dialog. Its focus scope wraps
    /// ([`TabWrap::Wrap`]) so Tab cycles among its interactive descendants.
    #[must_use]
    pub fn new() -> Self {
        Self {
            title: String::new(),
            description: String::new(),
            width: None,
            height: None,
            body: DialogBody::Description,
            footer: DialogFooter::None,
            dismiss_key: KeyChord::from(KeyCode::Esc),
            offset: CellOffset::default(),
            on_offset_change: None,
            on_dismiss: None,
            dismiss_on_backdrop: false,
            tab_wrap: TabWrap::Wrap,
            style: None,
            paint_area: Rect::default(),
            layout: DialogLayout::default(),
        }
    }

    /// The title shown in the dialog's top border.
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = title.into();
        self
    }

    /// A description paragraph for the main content area. The box auto-sizes to
    /// fit it. Ignored if a [`content`](Dialog::content) closure is set.
    #[must_use]
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        // Content wins whichever order the two were called in.
        if !matches!(self.body, DialogBody::Content { .. }) {
            self.body = DialogBody::Description;
        }
        self
    }

    /// Set the preferred outer width in terminal cells, including the border
    /// and padding. The width is clamped to the area supplied to the dialog.
    #[must_use]
    pub const fn outer_width(mut self, width: u16) -> Self {
        self.width = Some(width);
        self
    }

    /// Set the preferred outer height in terminal cells, including the border,
    /// padding, content, and footer. The height is clamped to the area supplied
    /// to the dialog and takes precedence over automatic content measurement.
    #[must_use]
    pub const fn outer_height(mut self, height: u16) -> Self {
        self.height = Some(height);
        self
    }

    /// Fill the main content area yourself. It supersedes
    /// [`description`](Dialog::description).
    ///
    /// The callback gets an ordinary [`DeclareCtx`] whose
    /// [`area`](DeclareCtx::area) is the content strip; paint into it and
    /// declare children with [`DeclareCtx::component`] as usual. Those
    /// children belong to the dialog's scope, sharing one sibling namespace
    /// with the footer's children and any [`action`](Dialog::action) ids.
    /// Focusable children just work: the runtime discovers them as they
    /// declare, so there is nothing to announce.
    ///
    /// The dialog cannot measure an arbitrary closure, so `height` states the
    /// content strip's exact height in terminal rows.
    ///
    /// The closure is `FnOnce`, so it may consume owned values, but it is stored
    /// on the retained component and so must capture only `'static` values.
    /// The render closure is `FnMut`, so build those values inside it: it
    /// builds them afresh each time it runs.
    #[must_use]
    pub fn content(
        mut self,
        height: u16,
        f: impl FnOnce(&mut DeclareCtx<'_, S, M>) + 'static,
    ) -> Self {
        self.body = DialogBody::Content {
            height,
            declare: Some(Box::new(f)),
        };
        self
    }

    /// Add a measured component to the standard action row.
    ///
    /// Actions are end-aligned with standard spacing. Insertion order is both
    /// visual order (left to right) and focus traversal order. Use
    /// [`footer`](Dialog::footer) instead when the row needs custom layout.
    /// Action ids share the Dialog sibling namespace with custom content
    /// children.
    ///
    /// `action` accepts any component that implements [`MeasuredComponent`],
    /// the trait for components that can report the size they need — that is
    /// what lets the action row lay them out. See the trait's implementors for
    /// the current set. Route footer content that is not one of them through
    /// [`footer`](Dialog::footer).
    ///
    /// # Panics
    ///
    /// Panics if a custom footer was already configured.
    #[must_use]
    pub fn action(
        mut self,
        id: impl Into<ChildId>,
        component: impl MeasuredComponent<S, M> + 'static,
    ) -> Self {
        assert!(
            !matches!(self.footer, DialogFooter::Custom { .. }),
            "standard dialog actions cannot be combined with a custom footer"
        );
        let id = id.into();
        let slot = ActionSlot {
            size: component.measure(),
            declare: Some(Box::new(move |ctx, area| {
                ctx.component(id, component, area);
            })),
        };
        match &mut self.footer {
            DialogFooter::Actions(actions) => actions.push(slot),
            footer => *footer = DialogFooter::Actions(vec![slot]),
        }
        self
    }

    /// Lay out a `height`-row footer yourself. It supersedes the standard
    /// [`action`](Dialog::action) row.
    ///
    /// Reach for this when the row needs something the standard layout does not
    /// do — a checkbox on the left, a status message beside the buttons. The
    /// callback follows the same rules as [`content`](Dialog::content): an
    /// ordinary [`DeclareCtx`] over the footer strip, children in the dialog's
    /// sibling namespace, `'static` captures.
    ///
    /// # Panics
    ///
    /// Panics if [`action`](Dialog::action) was already called. A dialog has one
    /// footer, standard or custom, not both.
    #[must_use]
    pub fn footer(
        mut self,
        height: u16,
        f: impl FnOnce(&mut DeclareCtx<'_, S, M>) + 'static,
    ) -> Self {
        assert!(
            !matches!(self.footer, DialogFooter::Actions(_)),
            "a custom dialog footer cannot be combined with standard actions"
        );
        self.footer = DialogFooter::Custom {
            height,
            declare: Some(Box::new(f)),
        };
        self
    }

    /// How far the box sits from its centered position, in cells.
    ///
    /// A dialog is centered by default; this shifts it. Pass the offset your app
    /// currently stores, each frame. On its own this just moves the box — pair it
    /// with [`on_offset_change`](Dialog::on_offset_change) to let the user drag
    /// it.
    #[must_use]
    pub const fn offset(mut self, offset: CellOffset) -> Self {
        self.offset = offset;
        self
    }

    /// Make the dialog draggable by its border, and say what to emit as it
    /// moves.
    ///
    /// Fires on every step of the drag rather than only on release, so the box
    /// follows the pointer live — which requires storing the offset and passing
    /// it back through [`offset`](Dialog::offset). The emitted value is clamped
    /// to keep the box inside the area supplied to the dialog.
    #[must_use]
    pub fn on_offset_change(mut self, on_change: impl Fn(CellOffset) -> M + 'static) -> Self {
        self.on_offset_change = Some(Box::new(on_change));
        self
    }

    /// Make the dismiss key — `Esc` unless [`dismiss_key`](Dialog::dismiss_key)
    /// says otherwise — dismiss the dialog, emitting the message `build`
    /// returns (the app names the close action — typically the same one the
    /// Cancel button emits). Without this the dialog emits no dismissal; when
    /// declared as a modal, the runtime still absorbs the unhandled key instead
    /// of routing it to the base UI.
    ///
    /// Wiring this is also what makes the dialog itself a focus target: focus
    /// prefers a focusable descendant (an action, a custom child) and falls
    /// back to the dialog only when there is none, so the dismiss key still
    /// has somewhere to land. A dialog without `on_dismiss` is never focused
    /// itself.
    #[must_use]
    pub fn on_dismiss(mut self, on_dismiss: impl Fn() -> M + 'static) -> Self {
        self.on_dismiss = Some(Box::new(on_dismiss));
        self
    }

    /// Make a click on the backdrop — a primary press and release anywhere in
    /// the dialog's area outside its box — dismiss the dialog too, emitting
    /// the [`on_dismiss`](Dialog::on_dismiss) message. Off by default, and
    /// meaningful only with `on_dismiss` bound.
    ///
    /// Meant for a dialog declared with [`DeclareCtx::modal`], whose backdrop
    /// already blocks the UI beneath: the dialog then takes pointer input over
    /// its whole area rather than only its box. Presses inside the box reach
    /// its children as before, and the end of a border drag never dismisses.
    /// With a popup open inside the dialog, such as a [`Select`](crate::Select)
    /// panel, the press closes the popup through its own dismissal before the
    /// release dismisses the dialog, so both hear that they closed.
    ///
    /// ```
    /// use ratcn::Dialog;
    ///
    /// # enum Msg { Close }
    /// let _dialog: Dialog<(), Msg> = Dialog::new()
    ///     .on_dismiss(|| Msg::Close)
    ///     .dismiss_on_backdrop();
    /// ```
    #[must_use]
    pub const fn dismiss_on_backdrop(mut self) -> Self {
        self.dismiss_on_backdrop = true;
        self
    }

    /// Which key dismisses the dialog (default `Esc`).
    ///
    /// Only meaningful together with [`on_dismiss`](Dialog::on_dismiss), which
    /// supplies the message to emit. Accepts anything that converts into a
    /// [`KeyChord`], so a bare `char` or [`KeyCode`] works, with
    /// [`ctrl`](KeyChord::ctrl) / [`alt`](KeyChord::alt) for combinations.
    /// Like every `KeyChord`, matching ignores Shift, so Shift+Esc still
    /// dismisses the default chord. For example:
    ///
    /// ```
    /// use ratcn::{Dialog, runtime::KeyChord};
    ///
    /// # enum Msg { Close }
    /// let _dialog: Dialog<(), Msg> = Dialog::new()
    ///     .on_dismiss(|| Msg::Close)
    ///     .dismiss_key(KeyChord::from('w').ctrl());
    /// ```
    #[must_use]
    pub fn dismiss_key(mut self, key: impl Into<KeyChord>) -> Self {
        self.dismiss_key = key.into();
        self
    }

    /// Override the Tab wrap-around behavior (default [`TabWrap::Wrap`]).
    #[must_use]
    pub const fn tab_wrap(mut self, wrap: TabWrap) -> Self {
        self.tab_wrap = wrap;
        self
    }

    /// Replace the theme-derived [`DialogStyle`].
    ///
    /// The closure receives the active theme on each declaration pass, so deriving
    /// the result from that argument follows runtime theme changes. Return a
    /// fixed style to keep the same colors under every theme.
    ///
    /// ```
    /// use ratcn::{Dialog, DialogStyle};
    ///
    /// let _dialog: Dialog<(), ()> = Dialog::new().style(|theme| {
    ///     let mut style = DialogStyle::from_theme(theme);
    ///     style.border = theme.accent;
    ///     style
    /// });
    /// ```
    #[must_use]
    pub fn style(mut self, style: impl Fn(&Theme) -> DialogStyle + 'static) -> Self {
        self.style = Some(Box::new(style));
        self
    }

    /// The standard action row, empty unless a footer of actions was built.
    fn actions(&self) -> &[ActionSlot<S, M>] {
        match &self.footer {
            DialogFooter::Actions(actions) => actions,
            DialogFooter::None | DialogFooter::Custom { .. } => &[],
        }
    }

    fn dims(&self) -> DialogDims<'_> {
        let action_height = self
            .actions()
            .iter()
            .map(|slot| slot.size.height)
            .max()
            .unwrap_or(0);
        let action_width = self
            .actions()
            .iter()
            .enumerate()
            .fold(0u16, |width, (index, slot)| {
                width
                    .saturating_add(slot.size.width)
                    .saturating_add(if index > 0 { ACTION_SPACING } else { 0 })
            });
        DialogDims {
            title: &self.title,
            description: &self.description,
            width: self.width,
            height: self.height,
            content_height: match &self.body {
                DialogBody::Content { height, .. } => Some(*height),
                DialogBody::Description => None,
            },
            footer_height: match &self.footer {
                DialogFooter::Custom { height, .. } => *height,
                DialogFooter::None | DialogFooter::Actions(_) => action_height,
            },
            footer_width: action_width,
        }
    }

    fn drag_enabled(&self) -> bool {
        self.on_offset_change.is_some()
    }

    fn backdrop_dismisses(&self) -> bool {
        self.dismiss_on_backdrop && self.on_dismiss.is_some()
    }
}

impl<S: 'static, M: 'static> Default for Dialog<S, M> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: 'static, M: 'static> Component<S, M> for Dialog<S, M> {
    fn declare(&mut self, ctx: &mut DeclareCtx<'_, S, M>) {
        let area = ctx.area();
        self.paint_area = area;
        let layout = dialog_layout(area, self.offset, &self.dims());
        self.layout = layout;
        match &mut self.body {
            DialogBody::Description => {}
            DialogBody::Content { declare, .. } => {
                if let Some(declare) = declare.take() {
                    ctx.in_area(layout.main_area, declare);
                }
            }
        }
        match &mut self.footer {
            DialogFooter::None => {}
            DialogFooter::Custom { declare, .. } => {
                if let Some(declare) = declare.take() {
                    ctx.in_area(layout.footer_area, declare);
                }
            }
            DialogFooter::Actions(actions) => {
                let constraints = actions
                    .iter()
                    .map(|slot| Constraint::Length(slot.size.width))
                    .collect::<Vec<_>>();
                let areas = Layout::horizontal(constraints)
                    .flex(Flex::End)
                    .spacing(ACTION_SPACING)
                    .split(layout.footer_area);
                for (slot, column) in actions.iter_mut().zip(areas.iter()) {
                    // Bottom-align each action within its column of the row.
                    let height = slot.size.height.min(column.height);
                    let area = Rect::new(
                        column.x,
                        column.bottom().saturating_sub(height),
                        column.width,
                        height,
                    );
                    if let Some(declare) = slot.declare.take() {
                        declare(ctx, area);
                    }
                }
            }
        }
    }

    fn paint(&mut self, ctx: &mut PaintCtx<'_, S>) {
        let layout = self.layout;
        let style = resolve_style(self.style.as_deref(), ctx.theme, DialogStyle::from_theme);
        // Queued where the dialog was declared, so the box lands beneath
        // everything declared inside it without being painted first here.
        paint_dialog_box(ctx, layout.box_area, &self.title, style);
        if matches!(self.body, DialogBody::Description) && !self.description.is_empty() {
            // Paint from the same wrap that sized the box (`wrapped_height` in
            // `dialog_box_base`), so the description can never clip or pad the
            // height it asked for.
            let lines = wrap_to_width(&self.description, usize::from(layout.main_area.width))
                .into_iter()
                .map(Line::from)
                .collect::<Vec<_>>();
            ctx.widget(
                Paragraph::new(lines).style(Style::default().fg(style.description_foreground)),
                layout.main_area,
            );
        }
        // The border is the drag handle: an open hand over it, closed while
        // it is held.
        let on_border = ctx
            .hover_position()
            .is_some_and(|position| is_border(layout.box_area, position.x, position.y));
        if ctx.pointer_captured() {
            ctx.set_pointer_shape(PointerShape::Grabbing);
        } else if self.drag_enabled() && on_border {
            ctx.set_pointer_shape(PointerShape::Grab);
        }
    }

    fn scope_options(&self, _state: &S) -> ScopeOptions {
        // A dialog itself is only a useful fallback focus target when it can
        // handle its dismiss key. Descendants remain independently focusable.
        ScopeOptions::default()
            .tab_wrap(self.tab_wrap)
            .focusable(self.on_dismiss.is_some())
    }

    fn interaction_area(&self, area: Rect, _state: &S) -> Rect {
        if self.backdrop_dismisses() {
            return area;
        }
        dialog_layout(area, self.offset, &self.dims()).box_area
    }

    fn handle_event(
        &mut self,
        event: &Event,
        _state: &S,
        ctx: &mut EventCtx<'_>,
    ) -> EventResult<M> {
        if let Event::Key(key) = event
            && self.dismiss_key.matches(key)
            && let Some(on_dismiss) = &self.on_dismiss
        {
            return EventResult::Emit(on_dismiss());
        }
        let Event::Mouse(mouse) = event else {
            return EventResult::Ignored;
        };
        // The box as declared; the interaction area is wider when the
        // backdrop dismisses, and paint_area keeps the original allocation
        // needed to clamp the app-owned offset.
        let box_area = self.layout.box_area;
        let backdrop =
            self.backdrop_dismisses() && !box_area.contains(Position::new(mouse.column, mouse.row));
        match mouse.kind {
            MouseKind::Down(MouseButton::Left) => {
                // Replace even a cancelled press, which never got a click.
                ctx.transient::<BackdropPress>().0 = backdrop;
                if backdrop {
                    // Let the popup's outside-press hook fire, but keep the
                    // focus fallback from taking the release for itself.
                    return EventResult::Consumed;
                }
            }
            MouseKind::Click(MouseButton::Left) => {
                let pressed_backdrop = std::mem::take(&mut ctx.transient::<BackdropPress>().0);
                if pressed_backdrop
                    && backdrop
                    && let Some(on_dismiss) = &self.on_dismiss
                {
                    return EventResult::Emit(on_dismiss());
                }
            }
            _ => {}
        }
        let can_start = self.drag_enabled() && is_border(box_area, mouse.column, mouse.row);
        // Anchor where the box is painted: after a resize the stored offset
        // can lie past the clamp, and the drag would not move until the
        // pointer had crossed the difference.
        let anchor = clamp_offset(self.paint_area, self.layout.base, self.offset);
        match ctx.drag(mouse, DragOptions::new(anchor).start_if(can_start)) {
            DragPhase::Down | DragPhase::Ended { .. } => EventResult::Consumed,
            DragPhase::Moved { offset, .. } => {
                self.on_offset_change
                    .as_ref()
                    .map_or(EventResult::Consumed, |on_offset_change| {
                        EventResult::Emit(on_offset_change(clamp_offset(
                            self.paint_area,
                            self.layout.base,
                            offset,
                        )))
                    })
            }
            DragPhase::Ignored => EventResult::Ignored,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        cell::RefCell,
        panic::{AssertUnwindSafe, catch_unwind},
        rc::Rc,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
    };

    use ratatui::layout::Size;

    use super::*;
    use crate::runtime::{
        FocusState, KeyEvent, Modifiers, MouseButton, MouseKind, PopupOptions, Ratcn,
    };
    use crate::test_support::{Driver, assert_border, key_with, mouse};

    #[derive(Default)]
    struct State {
        focus: FocusState,
        offset: CellOffset,
    }

    #[derive(Debug, Clone, PartialEq)]
    enum Msg {
        Focus(FocusState),
        Moved(CellOffset),
        Dismissed,
        PopupClosed,
        Activated,
        First,
        Second,
        Third,
    }

    /// A driver whose focus lives in the test state.
    fn driver(width: u16, height: u16) -> Driver<State, Msg> {
        Driver::with(
            Ratcn::new().focus(|state: &State| &state.focus, Msg::Focus),
            width,
            height,
        )
    }

    fn render_dialog(driver: &mut Driver<State, Msg>, state: &State, fail: bool) {
        let area = driver.area();
        driver.render(state, |ctx| {
            ctx.modal(
                ChildId::Static("dialog"),
                Dialog::new()
                    .offset(state.offset)
                    .on_offset_change(Msg::Moved)
                    .on_dismiss(|| Msg::Dismissed)
                    .title("Confirm"),
                area,
            );
            assert!(!fail, "failed pass");
        });
    }

    struct MeasuredProbe {
        marker: Msg,
        size: Size,
        disabled: bool,
        rendered: Rc<RefCell<Vec<(Msg, Rect)>>>,
    }

    impl Component<State, Msg> for MeasuredProbe {
        fn declare(&mut self, ctx: &mut DeclareCtx<'_, State, Msg>) {
            self.rendered
                .borrow_mut()
                .push((self.marker.clone(), ctx.area()));
        }

        fn handle_event(
            &mut self,
            event: &Event,
            _state: &State,
            _ctx: &mut EventCtx<'_>,
        ) -> EventResult<Msg> {
            if matches!(event, Event::Key(key) if key.code == KeyCode::Enter) {
                EventResult::Emit(self.marker.clone())
            } else {
                EventResult::Ignored
            }
        }

        fn scope_options(&self, _state: &State) -> ScopeOptions {
            ScopeOptions::default().focusable(!self.disabled)
        }
    }

    impl MeasuredComponent<State, Msg> for MeasuredProbe {
        fn measure(&self) -> Size {
            self.size
        }
    }

    fn probe(
        marker: Msg,
        width: u16,
        disabled: bool,
        rendered: &Rc<RefCell<Vec<(Msg, Rect)>>>,
    ) -> MeasuredProbe {
        MeasuredProbe {
            marker,
            size: Size::new(width, 1),
            disabled,
            rendered: Rc::clone(rendered),
        }
    }

    #[test]
    fn esc_emits_the_dismiss_message_when_wired() {
        let state = State::default();
        let mut driver = driver(60, 10);
        render_dialog(&mut driver, &state, false);

        assert_eq!(
            driver.event(Event::Key(KeyEvent::new(KeyCode::Esc)), &state),
            EventResult::Emit(Msg::Dismissed)
        );
        assert_eq!(
            driver.event(
                key_with(
                    KeyCode::Esc,
                    Modifiers {
                        shift: true,
                        ..Modifiers::NONE
                    },
                ),
                &state,
            ),
            EventResult::Emit(Msg::Dismissed),
            "KeyChord intentionally ignores Shift"
        );
    }

    #[test]
    fn esc_reaches_the_dialog_when_focus_is_parked_outside_the_modal() {
        let state = State {
            focus: FocusState::intent([ChildId::Static("gone")]),
            ..State::default()
        };
        let mut driver = driver(60, 10);
        render_dialog(&mut driver, &state, false);

        assert_eq!(
            driver.event(Event::Key(KeyEvent::new(KeyCode::Esc)), &state),
            EventResult::Emit(Msg::Dismissed)
        );
    }

    #[test]
    fn modified_esc_does_not_dismiss_and_is_absorbed_instead() {
        let state = State::default();
        let mut driver = driver(60, 10);
        render_dialog(&mut driver, &state, false);

        let ctrl_esc = key_with(
            KeyCode::Esc,
            Modifiers {
                ctrl: true,
                ..Modifiers::NONE
            },
        );
        assert_eq!(
            driver.event(ctrl_esc, &state),
            EventResult::Consumed,
            "a modified Esc is not the dismiss chord; the modal absorbs it"
        );
    }

    #[test]
    fn dismiss_key_replaces_esc_as_the_dismiss_chord() {
        let state = State::default();
        let mut driver = driver(60, 10);
        let area = driver.area();
        driver.render(&state, |ctx| {
            ctx.modal(
                ChildId::Static("dialog"),
                Dialog::new()
                    .on_dismiss(|| Msg::Dismissed)
                    .dismiss_key(KeyChord::from('w').ctrl()),
                area,
            );
        });

        assert_eq!(
            driver.event(Event::Key(KeyEvent::new(KeyCode::Esc)), &state),
            EventResult::Consumed,
            "Esc is no longer the dismiss chord once overridden"
        );
        let ctrl_w = Event::Key(KeyEvent {
            code: KeyCode::Char('w'),
            modifiers: Modifiers {
                ctrl: true,
                ..Modifiers::NONE
            },
        });
        assert_eq!(
            driver.event(ctrl_w, &state),
            EventResult::Emit(Msg::Dismissed)
        );
    }

    #[test]
    fn unhandled_event_is_absorbed_by_the_modal_layer() {
        let state = State::default();
        let mut driver = Driver::<State, Msg>::new(60, 10);
        let area = driver.area();
        driver.render(&state, |ctx| {
            ctx.modal(ChildId::Static("dialog"), Dialog::new(), area);
        });

        assert_eq!(
            driver.event(Event::Key(KeyEvent::new(KeyCode::Esc)), &state),
            EventResult::Consumed
        );
    }

    #[test]
    fn non_modal_dialog_routes_clicks_outside_its_box_to_a_button() {
        let state = State::default();
        let mut driver = Driver::<State, Msg>::new(60, 10);
        let area = driver.area();
        driver.render(&state, |ctx| {
            ctx.component(
                ChildId::Static("outside"),
                crate::Button::new("Outside").on_press(|| Msg::Activated),
                Rect::new(0, 0, 11, 1),
            );
            ctx.component(
                ChildId::Static("dialog"),
                Dialog::new().title("Confirm"),
                area,
            );
        });

        assert_eq!(
            driver.event(mouse(MouseKind::Click(MouseButton::Left), 1, 0), &state),
            EventResult::Emit(Msg::Activated),
            "the dialog only participates in hit-testing over its painted box"
        );
    }

    #[test]
    fn dialog_box_width_counts_title_cells_not_chars() {
        // 22 CJK chars = 44 cells; the box must widen past the 48-cell floor
        // to title + 6, not stay at 48 as a char count (22 + 6) would.
        let dialog = Dialog::<State, Msg>::new().title("日".repeat(22));

        let base = dialog_box_base(Rect::new(0, 0, 100, 30), &dialog.dims());
        assert_eq!(base.width, 50, "44-cell title + 6");
        assert_eq!(base.x, 25, "centered by cells");

        // Degenerate areas collapse instead of panicking.
        assert_eq!(
            dialog_box_base(Rect::new(0, 0, 0, 30), &dialog.dims()),
            Rect::ZERO
        );
        assert_eq!(
            dialog_box_base(Rect::new(0, 0, 100, 0), &dialog.dims()),
            Rect::ZERO
        );

        // Emoji are 2 cells each too: 22 rockets are 44 cells, not 22 chars.
        let dialog = Dialog::<State, Msg>::new().title("🚀".repeat(22));
        let base = dialog_box_base(Rect::new(0, 0, 100, 30), &dialog.dims());
        assert_eq!(base.width, 50, "44-cell emoji title + 6");
    }

    #[test]
    fn explicit_dimensions_control_the_outer_box_and_clamp_to_the_area() {
        let dialog = Dialog::<State, Msg>::new()
            .title("Dialog")
            .description("description")
            .outer_width(32)
            .outer_height(9);

        assert_eq!(
            dialog_box_base(Rect::new(0, 0, 80, 24), &dialog.dims()),
            Rect::new(24, 8, 32, 9)
        );
        assert_eq!(
            dialog_box_base(Rect::new(0, 0, 20, 6), &dialog.dims()),
            Rect::new(0, 0, 20, 6)
        );
    }

    #[test]
    fn description_auto_height_counts_explicit_and_hard_wrapped_lines() {
        let dialog = Dialog::<State, Msg>::new()
            .title("Dialog")
            .description("abcdefghijklmnopqrstu\nsecond")
            .outer_width(14);

        let area = dialog_box_base(Rect::new(0, 0, 80, 24), &dialog.dims());
        assert_eq!(
            area.height, 8,
            "three hard-wrapped rows plus one explicit row and chrome"
        );
    }

    #[test]
    fn outer_width_does_not_override_description_auto_sizing() {
        let dialog = Dialog::<State, Msg>::new()
            .outer_width(14)
            .description("abcdefghijklmnopqrstu\nsecond");

        let area = dialog_box_base(Rect::new(0, 0, 80, 30), &dialog.dims());

        assert_eq!(
            area.height, 8,
            "description remains the automatic size source"
        );
    }

    #[test]
    fn dialog_box_painted_for_a_cjk_title_spans_the_measured_width() {
        let state = State::default();
        let theme = Theme::default_dark();
        let title = "日".repeat(22); // 44 cells → a 50-cell box at x 25..75.
        let mut driver = Driver::<State, Msg>::new(100, 20);
        let area = driver.area();
        driver.render(&state, |ctx| {
            ctx.modal(
                ChildId::Static("dialog"),
                Dialog::new().title(title.clone()),
                area,
            );
        });

        let buffer = driver.buffer();
        let framed = |x: u16| {
            (0..20).any(|y| buffer.cell((x, y)).expect("frame column cell").fg == theme.ring)
        };
        assert!(framed(25), "border on the measured left edge");
        assert!(framed(74), "border on the measured right edge");
        assert!(!framed(24), "nothing painted left of the box");
        assert!(!framed(75), "nothing painted right of the box");
    }

    #[test]
    fn dialog_visual_frame_uses_the_ring_and_surface() {
        let state = State::default();
        let theme = Theme::default_dark();
        let mut driver = Driver::<State, Msg>::new(60, 10);
        let area = driver.area();
        driver.render(&state, |ctx| {
            ctx.modal(
                ChildId::Static("dialog"),
                Dialog::new().title("Confirm"),
                area,
            );
        });

        let buffer = driver.buffer();
        let border_cell = buffer.cell((6, 3)).expect("top-left border");
        let title_cell = buffer.cell((8, 3)).expect("title text");
        let body_cell = buffer.cell((7, 4)).expect("dialog body");

        assert_eq!(border_cell.fg, theme.ring);
        assert_eq!(title_cell.fg, theme.ring);
        assert_eq!(body_cell.bg, theme.surface);
    }

    #[test]
    fn custom_dialog_style_paints_every_configurable_color() {
        let state = State::default();
        let style = DialogStyle {
            border: Color::Red,
            title_foreground: Color::Green,
            background: Color::Blue,
            description_foreground: Color::Yellow,
            border_style: BorderStyle::Single,
        };
        let mut driver = Driver::<State, Msg>::new(60, 10);
        let area = driver.area();
        driver.render(&state, |ctx| {
            ctx.component(
                ChildId::Static("dialog"),
                Dialog::new()
                    .title("Confirm")
                    .description("Description")
                    .style(move |_| style),
                area,
            );
        });

        // The 48x5 box is centered in 60x10: border at (6, 3), title text two
        // cells in, and the description on the first inner row at (8, 5).
        assert_eq!(driver.cell(6, 3).fg, style.border);
        assert_eq!(driver.cell(8, 3).fg, style.title_foreground);
        assert_eq!(driver.cell(7, 4).bg, style.background);
        assert_eq!(driver.cell(8, 5).fg, style.description_foreground);
    }

    /// A modal dialog with a dismiss hook, a draggable border, and one action,
    /// optionally dismissed by a click on its backdrop, and optionally holding
    /// an open popup with a dismiss hook of its own.
    fn render_backdrop_dialog(
        driver: &mut Driver<State, Msg>,
        state: &State,
        backdrop: bool,
        popup: bool,
    ) {
        let area = driver.area();
        driver.render(state, |ctx| {
            let dialog = Dialog::new()
                .offset(state.offset)
                .on_offset_change(Msg::Moved)
                .on_dismiss(|| Msg::Dismissed)
                .title("Confirm")
                .content(1, move |ctx| {
                    if popup {
                        let at = Rect::new(ctx.area().x, ctx.area().y, 4, 1);
                        ctx.popup(
                            "panel",
                            at,
                            PopupOptions::default().on_dismiss(|| Msg::PopupClosed),
                            |ctx| ctx.paint_widget(Paragraph::new("pick"), at),
                        );
                    }
                })
                .action("ok", crate::Button::new("OK").on_press(|| Msg::Activated));
            let dialog = if backdrop {
                dialog.dismiss_on_backdrop()
            } else {
                dialog
            };
            ctx.modal(ChildId::Static("dialog"), dialog, area);
        });
    }

    /// A press and release of `button` at one cell, answering for the release.
    fn click_at(
        driver: &mut Driver<State, Msg>,
        state: &State,
        button: MouseButton,
        column: u16,
        row: u16,
    ) -> (EventResult<Msg>, EventResult<Msg>) {
        let press = driver.event(mouse(MouseKind::Down(button), column, row), state);
        let release = driver.event(mouse(MouseKind::Up(button), column, row), state);
        (press, release)
    }

    /// The opt-in: a click on the dimmed backdrop is the dismissal, as in
    /// shadcn. Without it the modal layer swallows the click, as it always
    /// has, so existing dialogs do not start closing on stray clicks.
    #[test]
    fn a_backdrop_click_dismisses_only_when_opted_in() {
        let state = State::default();
        for backdrop in [true, false] {
            let mut driver = driver(60, 10);
            render_backdrop_dialog(&mut driver, &state, backdrop, false);
            for (column, row) in [(0, 0), (59, 9), (5, 3)] {
                let (press, release) =
                    click_at(&mut driver, &state, MouseButton::Left, column, row);
                assert_eq!(press, EventResult::Consumed, "({column}, {row})");
                assert_eq!(
                    release == EventResult::Emit(Msg::Dismissed),
                    backdrop,
                    "backdrop {backdrop}, click at ({column}, {row}): {release:?}"
                );
            }
        }
    }

    /// Only a click that starts on the backdrop dismisses: a press inside the
    /// box that drifts out before its release is not one, whether it starts
    /// in empty space or on a border nothing drags, and a border drag that
    /// ends over the backdrop moves the dialog.
    #[test]
    fn a_press_inside_the_box_released_over_the_backdrop_does_not_dismiss() {
        let state = State::default();
        let mut driver = driver(60, 10);
        render_backdrop_dialog(&mut driver, &state, true, false);
        for (column, row) in [(20, 4), (6, 3)] {
            driver.event(
                mouse(MouseKind::Down(MouseButton::Left), column, row),
                &state,
            );
            driver.event(mouse(MouseKind::Moved, 1, 1), &state);
            assert_ne!(
                driver.event(mouse(MouseKind::Up(MouseButton::Left), 1, 1), &state),
                EventResult::Emit(Msg::Dismissed),
                "pressed at ({column}, {row})"
            );
        }

        // The same with a border nothing drags.
        let mut fixed = self::driver(60, 10);
        let area = fixed.area();
        fixed.render(&state, |ctx| {
            ctx.modal(
                ChildId::Static("dialog"),
                Dialog::new()
                    .title("Confirm")
                    .on_dismiss(|| Msg::Dismissed)
                    .dismiss_on_backdrop(),
                area,
            );
        });
        fixed.event(mouse(MouseKind::Down(MouseButton::Left), 6, 3), &state);
        fixed.event(mouse(MouseKind::Moved, 1, 1), &state);
        assert_ne!(
            fixed.event(mouse(MouseKind::Up(MouseButton::Left), 1, 1), &state),
            EventResult::Emit(Msg::Dismissed)
        );
        // A press that starts on the backdrop still dismisses after it.
        assert_eq!(
            click_at(&mut fixed, &state, MouseButton::Left, 1, 1).1,
            EventResult::Emit(Msg::Dismissed)
        );
    }

    /// Only the primary button dismisses, as only it clicks a control.
    #[test]
    fn a_secondary_click_on_the_backdrop_does_not_dismiss() {
        let state = State::default();
        let mut driver = driver(60, 10);
        render_backdrop_dialog(&mut driver, &state, true, false);
        for button in [MouseButton::Right, MouseButton::Middle] {
            let (_, release) = click_at(&mut driver, &state, button, 0, 0);
            assert_ne!(release, EventResult::Emit(Msg::Dismissed), "{button:?}");
        }
    }

    /// Opting in widens where the dialog takes the pointer, not what happens
    /// inside its box: the box itself never dismisses, and its children are
    /// still hit first.
    #[test]
    fn with_backdrop_dismissal_the_box_and_its_children_behave_as_before() {
        let state = State::default();
        let mut driver = driver(60, 10);
        render_backdrop_dialog(&mut driver, &state, true, false);

        let (_, release) = click_at(&mut driver, &state, MouseButton::Left, 20, 4);
        assert_ne!(release, EventResult::Emit(Msg::Dismissed), "inside the box");
        let (column, row) = (0..10)
            .find_map(|row| {
                let column = driver.row(row).find(" OK ")?;
                Some((u16::try_from(column).ok()? + 1, row))
            })
            .expect("the action is painted");
        assert_eq!(
            click_at(&mut driver, &state, MouseButton::Left, column, row).1,
            EventResult::Emit(Msg::Activated)
        );
    }

    /// The backdrop is wherever the box is not, including where a dragged
    /// box used to be.
    #[test]
    fn the_backdrop_follows_a_dragged_box() {
        let state = State {
            offset: CellOffset::new(20, 0),
            ..State::default()
        };
        let mut driver = driver(80, 10);
        render_backdrop_dialog(&mut driver, &state, true, false);
        let left = (0..80)
            .find(|&column| driver.cell(column, 4).symbol() == "│")
            .expect("the box's left border");
        assert!(left > 16, "the box moved right, to {left}");

        let (_, release) = click_at(&mut driver, &state, MouseButton::Left, left - 1, 4);
        assert_eq!(
            release,
            EventResult::Emit(Msg::Dismissed),
            "left of the moved box"
        );
        let (_, release) = click_at(&mut driver, &state, MouseButton::Left, left + 2, 4);
        assert_ne!(
            release,
            EventResult::Emit(Msg::Dismissed),
            "inside the moved box"
        );
    }

    /// The press closes the popup and the release closes the dialog. Even
    /// when focus is parked, the release must not be spent moving focus
    /// to the first control in the dialog instead.
    #[test]
    fn a_backdrop_click_closes_an_open_popup_before_the_dialog() {
        for focus in [
            FocusState::default(),
            FocusState::none(),
            FocusState::intent(["dialog", "gone"]),
        ] {
            let state = State {
                focus,
                ..State::default()
            };
            let mut driver = driver(60, 10);
            render_backdrop_dialog(&mut driver, &state, true, true);
            let press = driver.event(mouse(MouseKind::Down(MouseButton::Left), 0, 0), &state);
            assert_eq!(press, EventResult::Emit(Msg::PopupClosed));

            render_backdrop_dialog(&mut driver, &state, true, false);
            let release = driver.event(mouse(MouseKind::Up(MouseButton::Left), 0, 0), &state);
            assert_eq!(
                release,
                EventResult::Emit(Msg::Dismissed),
                "{:?}",
                state.focus
            );
        }
    }

    /// A cancelled press gets no click to clear its mark. A later press
    /// inside the box must replace it even if the option is off at the time.
    #[test]
    fn a_cancelled_backdrop_press_cannot_dismiss_a_later_click() {
        let state = State::default();
        let mut driver = driver(60, 10);
        render_backdrop_dialog(&mut driver, &state, true, false);
        driver.event(mouse(MouseKind::Down(MouseButton::Left), 0, 0), &state);
        driver.event(mouse(MouseKind::Exited, 0, 0), &state);

        render_backdrop_dialog(&mut driver, &state, false, false);
        driver.event(mouse(MouseKind::Down(MouseButton::Left), 20, 4), &state);
        render_backdrop_dialog(&mut driver, &state, true, false);
        assert_eq!(
            driver.event(mouse(MouseKind::Up(MouseButton::Left), 0, 0), &state),
            EventResult::Consumed
        );
    }

    /// Without a dismiss hook there is nothing to emit, so the opt-in leaves
    /// the dialog's pointer area at its box, and a non-modal dialog keeps
    /// letting clicks through to what lies outside it.
    #[test]
    fn backdrop_dismissal_needs_a_dismiss_hook() {
        let state = State::default();
        let mut driver = Driver::<State, Msg>::new(60, 10);
        let area = driver.area();
        driver.render(&state, |ctx| {
            ctx.component(
                ChildId::Static("outside"),
                crate::Button::new("Outside").on_press(|| Msg::Activated),
                Rect::new(0, 0, 11, 1),
            );
            ctx.component(
                ChildId::Static("dialog"),
                Dialog::new().title("Confirm").dismiss_on_backdrop(),
                area,
            );
        });
        assert_eq!(
            driver.event(mouse(MouseKind::Click(MouseButton::Left), 1, 0), &state),
            EventResult::Emit(Msg::Activated)
        );
    }

    #[test]
    fn dragging_the_dialog_border_moves_it_live() {
        let mut state = State::default();
        let mut driver = driver(60, 10);
        render_dialog(&mut driver, &state, false);

        // Press on the box's top-left border (it is centered at column 6, row 3).
        assert_eq!(
            driver.event(mouse(MouseKind::Down(MouseButton::Left), 6, 3), &state),
            EventResult::Consumed
        );
        // The drag emits the new offset live (every step), not on release; apply
        // it the way the app's `update` would.
        match driver.event(mouse(MouseKind::Moved, 10, 5), &state) {
            EventResult::Emit(Msg::Moved(offset)) => {
                assert_eq!(offset, CellOffset::new(4, 2));
                state.offset = offset;
            }
            other => panic!("expected a live move, got {other:?}"),
        }

        // Once the offset is in state, the box renders shifted: its top-left
        // border now sits at the dragged corner.
        render_dialog(&mut driver, &state, false);
        assert_eq!(driver.cell(10, 5).fg, Theme::default_dark().ring);

        // Release ends the drag without emitting again.
        assert_eq!(
            driver.event(mouse(MouseKind::Up(MouseButton::Left), 59, 9), &state),
            EventResult::Consumed
        );
    }

    /// The border offers the grab hand only where a press would drag, and
    /// keeps it closed for the whole drag, the pointer wherever it went.
    #[test]
    fn the_draggable_border_shows_a_grab_hand() {
        let mut state = State::default();
        let mut driver = driver(60, 10);
        render_dialog(&mut driver, &state, false);
        let shape_after = |driver: &mut Driver<State, Msg>, event, state: &mut State| {
            if let EventResult::Emit(Msg::Moved(offset)) = driver.event(event, state) {
                state.offset = offset;
            }
            render_dialog(driver, state, false);
            driver.ratcn.pointer_shape()
        };

        let border = mouse(MouseKind::Moved, 6, 3);
        assert_eq!(
            shape_after(&mut driver, border.clone(), &mut state),
            PointerShape::Grab
        );
        let inside = mouse(MouseKind::Moved, 9, 5);
        assert_eq!(
            shape_after(&mut driver, inside, &mut state),
            PointerShape::Default
        );

        shape_after(&mut driver, border.clone(), &mut state);
        let press = mouse(MouseKind::Down(MouseButton::Left), 6, 3);
        assert_eq!(
            shape_after(&mut driver, press, &mut state),
            PointerShape::Grabbing
        );
        let far = mouse(MouseKind::Moved, 30, 9);
        assert_eq!(
            shape_after(&mut driver, far, &mut state),
            PointerShape::Grabbing
        );
        let release = mouse(MouseKind::Up(MouseButton::Left), 30, 9);
        assert_ne!(
            shape_after(&mut driver, release, &mut state),
            PointerShape::Grabbing
        );
    }

    #[test]
    fn dialog_drag_requires_a_primary_button_and_offset_handler() {
        // The runtime hands the dialog its painted box as the event area; the
        // press lands on that box's top-left border corner.
        let area = Rect::new(0, 0, 60, 10);
        let mut fixed = Dialog::<State, Msg>::new().title("Confirm");
        let box_area = fixed.interaction_area(area, &State::default());
        assert_eq!(box_area, Rect::new(6, 3, 48, 4));
        let border = |button| mouse(MouseKind::Down(button), box_area.x, box_area.y);
        assert_eq!(
            fixed.handle_event(
                &border(MouseButton::Left),
                &State::default(),
                &mut EventCtx::default().with_area(box_area),
            ),
            EventResult::Ignored
        );

        let mut draggable = Dialog::<State, Msg>::new()
            .title("Confirm")
            .on_offset_change(Msg::Moved);
        for button in [MouseButton::Right, MouseButton::Middle] {
            assert_eq!(
                draggable.handle_event(
                    &border(button),
                    &State::default(),
                    &mut EventCtx::default().with_area(box_area),
                ),
                EventResult::Ignored
            );
        }
    }

    #[test]
    fn events_keep_the_rendered_offset_until_the_next_frame() {
        let mut state = State::default();
        let mut driver = Driver::new(60, 10);
        render_dialog(&mut driver, &state, false);
        state.offset = CellOffset::new(4, 2);

        assert_eq!(
            driver.event(mouse(MouseKind::Down(MouseButton::Left), 6, 3), &state),
            EventResult::Consumed
        );
        assert_eq!(
            driver.event(mouse(MouseKind::Moved, 7, 3), &state),
            EventResult::Emit(Msg::Moved(CellOffset::new(1, 0)))
        );
    }

    /// A resize can clamp the painted box short of the stored offset. The
    /// drag must start from where the box is painted: anchored at the stored
    /// offset, the first cells of movement land past the clamp and the box
    /// does not follow the pointer.
    #[test]
    fn a_drag_after_a_resize_starts_from_the_clamped_box() {
        let mut driver = driver(80, 12);
        let state = State {
            offset: CellOffset::new(14, 0),
            ..State::default()
        };
        let render = |driver: &mut Driver<State, Msg>, state: &State| {
            let area = driver.area();
            driver.render(state, |ctx| {
                ctx.modal(
                    ChildId::Static("dialog"),
                    Dialog::new()
                        .title("T")
                        .outer_width(20)
                        .outer_height(5)
                        .offset(state.offset)
                        .on_offset_change(Msg::Moved),
                    area,
                );
            });
        };
        render(&mut driver, &state);
        driver.terminal.backend_mut().resize(40, 12);
        render(&mut driver, &state);
        // Centered at x 10 in 40 columns, so the offset clamps to +10 and the
        // box's top-left corner paints at (20, 4).
        assert_eq!(driver.row(4).find('╭'), Some(20));

        assert_eq!(
            driver.event(mouse(MouseKind::Down(MouseButton::Left), 22, 4), &state),
            EventResult::Consumed
        );
        assert_eq!(
            driver.event(mouse(MouseKind::Moved, 21, 4), &state),
            EventResult::Emit(Msg::Moved(CellOffset::new(9, 0)))
        );
    }

    #[test]
    fn failed_pass_preserves_the_rendered_offset_and_geometry() {
        let mut state = State::default();
        let mut driver = Driver::new(60, 10);
        render_dialog(&mut driver, &state, false);
        state.offset = CellOffset::new(4, 2);

        let failed = catch_unwind(AssertUnwindSafe(|| {
            render_dialog(&mut driver, &state, true);
        }));

        assert!(failed.is_err());
        assert_eq!(
            driver.event(mouse(MouseKind::Down(MouseButton::Left), 6, 3), &state),
            EventResult::Consumed
        );
        assert_eq!(
            driver.event(mouse(MouseKind::Moved, 7, 3), &state),
            EventResult::Emit(Msg::Moved(CellOffset::new(1, 0)))
        );
    }

    struct CountedComposite {
        declares: Arc<AtomicUsize>,
    }

    impl Component<State, Msg> for CountedComposite {
        fn declare(&mut self, ctx: &mut DeclareCtx<'_, State, Msg>) {
            self.declares.fetch_add(1, Ordering::SeqCst);
            let area = ctx.area();
            ctx.component(
                ChildId::Static("inner"),
                crate::Button::new("Inner").on_press(|| Msg::Activated),
                area,
            );
        }

        fn scope_options(&self, _state: &State) -> ScopeOptions {
            ScopeOptions::default()
        }
    }

    #[test]
    fn dialog_declares_composite_child_once_and_routes_to_its_descendant() {
        let declares = Arc::new(AtomicUsize::new(0));
        let child_declares = Arc::clone(&declares);
        let state = State {
            focus: FocusState::intent([
                ChildId::Static("dialog"),
                ChildId::Static("composite"),
                ChildId::Static("inner"),
            ]),
            ..State::default()
        };
        let mut driver = driver(30, 8);
        let area = driver.area();
        driver.render(&state, |ctx| {
            let child_declares = Arc::clone(&child_declares);
            ctx.modal(
                ChildId::Static("dialog"),
                Dialog::new().footer(1, move |ctx| {
                    let area = ctx.area();
                    ctx.component(
                        ChildId::Static("composite"),
                        CountedComposite {
                            declares: Arc::clone(&child_declares),
                        },
                        area,
                    );
                }),
                area,
            );
        });

        // Once: the frame declares once, so a body closure hands its child
        // over exactly one time.
        assert_eq!(declares.load(Ordering::SeqCst), 1);
        assert_eq!(
            driver.event(Event::Key(KeyEvent::new(KeyCode::Enter)), &state),
            EventResult::Emit(Msg::Activated)
        );
    }

    struct OptionFocusable;

    impl Component<State, Msg> for OptionFocusable {
        fn declare(&mut self, _ctx: &mut DeclareCtx<'_, State, Msg>) {}

        fn scope_options(&self, _state: &State) -> ScopeOptions {
            ScopeOptions::default().focusable(true)
        }

        fn handle_event(
            &mut self,
            event: &Event,
            _state: &State,
            _ctx: &mut EventCtx<'_>,
        ) -> EventResult<Msg> {
            if matches!(event, Event::Key(key) if key.code == KeyCode::Enter) {
                EventResult::Emit(Msg::Activated)
            } else {
                EventResult::Ignored
            }
        }
    }

    #[test]
    fn dialog_counts_child_scope_option_self_focusability() {
        let state = State {
            focus: FocusState::intent([
                ChildId::Static("dialog"),
                ChildId::Static("option-focusable"),
            ]),
            ..State::default()
        };
        let mut driver = driver(30, 8);
        let area = driver.area();
        driver.render(&state, |ctx| {
            ctx.modal(
                ChildId::Static("dialog"),
                Dialog::new().footer(1, |ctx| {
                    let area = ctx.area();
                    ctx.component(ChildId::Static("option-focusable"), OptionFocusable, area);
                }),
                area,
            );
        });

        assert_eq!(
            driver.event(Event::Key(KeyEvent::new(KeyCode::Enter)), &state),
            EventResult::Emit(Msg::Activated)
        );
    }

    #[test]
    fn content_replaces_the_description_in_either_call_order() {
        for description_first in [true, false] {
            let state = State::default();
            let content_area = Rc::new(RefCell::new(None));
            let mut driver = Driver::<State, Msg>::new(60, 12);
            let area = driver.area();
            driver.render(&state, |ctx| {
                let observed = Rc::clone(&content_area);
                let content = move |ctx: &mut DeclareCtx<'_, State, Msg>| {
                    *observed.borrow_mut() = Some(ctx.area());
                };
                let dialog = if description_first {
                    Dialog::new().description("ignored").content(3, content)
                } else {
                    Dialog::new().content(3, content).description("ignored")
                };
                ctx.modal(ChildId::Static("dialog"), dialog, area);
            });

            let main_area = content_area
                .borrow()
                .expect("the content closure owns the main area");
            assert_eq!(
                main_area.height, 3,
                "the box is sized from the content height, not the description"
            );
        }
    }

    #[test]
    fn an_empty_description_leaves_the_main_area_unpainted() {
        let state = State::default();
        let theme = Theme::default_dark();
        let mut driver = Driver::<State, Msg>::new(60, 12);
        let area = driver.area();
        driver.render(&state, |ctx| {
            ctx.modal(
                ChildId::Static("dialog"),
                Dialog::new()
                    .title("Confirm")
                    .outer_height(8)
                    .description(""),
                area,
            );
        });

        // The 48x8 box sits at (6, 2) in 60x12; its main area starts at
        // (8, 4) and has rows a paragraph could have covered.
        assert_eq!(
            driver.cell(6, 2).fg,
            theme.ring,
            "the box is where expected"
        );
        assert_ne!(
            driver.cell(8, 4).fg,
            theme.muted_foreground,
            "an empty description paints no paragraph over the box"
        );
    }

    #[test]
    fn custom_children_use_runtime_duplicate_id_validation() {
        let state = State::default();
        let mut driver = Driver::<State, Msg>::new(60, 10);

        let failed = catch_unwind(AssertUnwindSafe(|| {
            let area = driver.area();
            driver.render(&state, |ctx| {
                ctx.modal(
                    ChildId::Static("dialog"),
                    Dialog::new().footer(1, |ctx| {
                        let area = ctx.area();
                        for _ in 0..2 {
                            ctx.component(ChildId::Static("duplicate"), OptionFocusable, area);
                        }
                    }),
                    area,
                );
            });
        }));

        assert!(failed.is_err());
    }

    #[test]
    fn custom_content_and_standard_actions_share_the_dialog_id_namespace() {
        let state = State::default();
        let rendered = Rc::new(RefCell::new(Vec::new()));
        let mut driver = Driver::<State, Msg>::new(60, 10);

        let failed = catch_unwind(AssertUnwindSafe(|| {
            let area = driver.area();
            driver.render(&state, |ctx| {
                ctx.modal(
                    ChildId::Static("dialog"),
                    Dialog::new()
                        .content(2, |ctx| {
                            ctx.component(
                                ChildId::Static("duplicate"),
                                OptionFocusable,
                                ctx.area(),
                            );
                        })
                        .action("duplicate", probe(Msg::Activated, 8, false, &rendered)),
                    area,
                );
            });
        }));

        assert!(failed.is_err());
    }

    #[test]
    fn standard_action_visual_order_matches_tab_order() {
        let rendered = Rc::new(RefCell::new(Vec::new()));
        let mut state = State {
            focus: FocusState::intent([ChildId::Static("dialog"), ChildId::Static("first")]),
            ..State::default()
        };
        let mut driver = driver(60, 10);
        let area = driver.area();
        driver.render(&state, |ctx| {
            ctx.modal(
                ChildId::Static("dialog"),
                Dialog::new()
                    .action("first", probe(Msg::First, 7, false, &rendered))
                    .action("second", probe(Msg::Second, 9, false, &rendered)),
                area,
            );
        });

        let rendered = rendered.borrow();
        assert_eq!(rendered.len(), 2);
        assert_eq!(rendered[0].0, Msg::First);
        assert_eq!(rendered[1].0, Msg::Second);
        assert!(rendered[0].1.x < rendered[1].1.x);
        drop(rendered);

        assert_eq!(
            driver.event(Event::Key(KeyEvent::new(KeyCode::Enter)), &state),
            EventResult::Emit(Msg::First)
        );
        let EventResult::Emit(Msg::Focus(focus)) =
            driver.event(Event::Key(KeyEvent::new(KeyCode::Tab)), &state)
        else {
            panic!("Tab should move to the second action");
        };
        assert_eq!(
            focus.path(),
            &[ChildId::Static("dialog"), ChildId::Static("second"),]
        );
        state.focus = focus;
        assert_eq!(
            driver.event(Event::Key(KeyEvent::new(KeyCode::Enter)), &state),
            EventResult::Emit(Msg::Second)
        );
    }

    #[test]
    fn action_row_is_end_aligned_at_measured_widths_with_standard_spacing() {
        let rendered = Rc::new(RefCell::new(Vec::new()));
        let state = State::default();
        let mut driver = Driver::<State, Msg>::new(60, 10);
        let area = driver.area();
        driver.render(&state, |ctx| {
            ctx.modal(
                ChildId::Static("dialog"),
                Dialog::new()
                    .action("first", probe(Msg::First, 7, false, &rendered))
                    .action("second", probe(Msg::Second, 9, false, &rendered)),
                area,
            );
        });

        // The 48-cell box spans columns 6..54, so the footer strip runs
        // 8..52 and the row is flushed against its right edge.
        let rendered = rendered.borrow();
        assert_eq!(
            rendered[0],
            (Msg::First, Rect::new(34, 5, 7, 1)),
            "each action is rendered at the width it measured"
        );
        assert_eq!(
            rendered[1],
            (Msg::Second, Rect::new(43, 5, 9, 1)),
            "ACTION_SPACING cells after the first, ending on the strip's edge"
        );
    }

    #[test]
    fn disabled_standard_action_is_laid_out_but_skipped_by_tab() {
        let rendered = Rc::new(RefCell::new(Vec::new()));
        let state = State {
            focus: FocusState::intent([ChildId::Static("dialog"), ChildId::Static("first")]),
            ..State::default()
        };
        let mut driver = driver(60, 10);
        let area = driver.area();
        driver.render(&state, |ctx| {
            ctx.modal(
                ChildId::Static("dialog"),
                Dialog::new()
                    .action("first", probe(Msg::First, 7, false, &rendered))
                    .action("disabled", probe(Msg::Second, 8, true, &rendered))
                    .action("third", probe(Msg::Third, 7, false, &rendered)),
                area,
            );
        });

        let rendered = rendered.borrow();
        assert_eq!(rendered.len(), 3);
        assert!(rendered[0].1.x < rendered[1].1.x);
        assert!(rendered[1].1.x < rendered[2].1.x);
        drop(rendered);

        let EventResult::Emit(Msg::Focus(focus)) =
            driver.event(Event::Key(KeyEvent::new(KeyCode::Tab)), &state)
        else {
            panic!("Tab should skip the disabled action");
        };
        assert_eq!(
            focus.path(),
            &[ChildId::Static("dialog"), ChildId::Static("third"),]
        );
    }

    #[test]
    fn custom_footer_and_standard_actions_conflict_in_either_order() {
        let footer_then_action = catch_unwind(AssertUnwindSafe(|| {
            let _ = Dialog::<State, Msg>::new()
                .footer(1, |_| {})
                .action("save", crate::Button::new("Save").on_press(|| Msg::First));
        }));
        assert!(footer_then_action.is_err());

        let action_then_footer = catch_unwind(AssertUnwindSafe(|| {
            let _ = Dialog::<State, Msg>::new()
                .action("save", crate::Button::new("Save").on_press(|| Msg::First))
                .footer(1, |_| {});
        }));
        assert!(action_then_footer.is_err());
    }

    #[test]
    fn custom_footer_receives_configured_height() {
        let footer_area = Rc::new(RefCell::new(Rect::ZERO));
        let observed = Rc::clone(&footer_area);
        let state = State::default();
        let mut driver = Driver::<State, Msg>::new(60, 12);
        let area = driver.area();
        driver.render(&state, |ctx| {
            let observed = Rc::clone(&observed);
            ctx.modal(
                ChildId::Static("dialog"),
                Dialog::new().footer(3, move |ctx| {
                    *observed.borrow_mut() = ctx.area();
                }),
                area,
            );
        });

        assert_eq!(footer_area.borrow().height, 3);
    }

    #[test]
    fn standard_actions_handle_narrow_and_short_areas() {
        for (width, height) in [(8, 5), (3, 2)] {
            let state = State::default();
            let mut driver = driver(width, height);
            let area = driver.area();
            driver.render(&state, |ctx| {
                ctx.modal(
                    ChildId::Static("dialog"),
                    Dialog::new()
                        .action(
                            "cancel",
                            crate::Button::new("Cancel").on_press(|| Msg::Second),
                        )
                        .action("save", crate::Button::new("Save").on_press(|| Msg::First)),
                    area,
                );
            });
        }
    }

    #[test]
    fn dialog_with_content_renders_into_a_short_area_without_panicking() {
        let state = State::default();
        let mut driver = driver(40, 6);

        let area = driver.area();
        driver.render(&state, |ctx| {
            let dialog = Dialog::new()
                .title("Confirm")
                .content(2, |_| {})
                .footer(1, |ctx| {
                    let area = ctx.area();
                    ctx.component(
                        ChildId::Static("ok"),
                        crate::Button::new("OK").on_press(|| Msg::Activated),
                        area,
                    );
                });
            ctx.modal(ChildId::Static("dialog"), dialog, area);
        });
    }

    /// Trace 5, with real components: a form field in a modal dialog over a
    /// base with its own button.
    mod nested {
        use super::*;
        use crate::test_support::key;
        use crate::{Button, Input, InputState, Tooltip};

        #[derive(Default)]
        struct Form {
            focus: FocusState,
            name: InputState,
            tip_open: bool,
        }

        #[derive(Debug, Clone, PartialEq)]
        enum Ev {
            Focus(FocusState),
            Edited,
            Tip(bool),
            Dismissed,
            BasePressed,
        }

        fn driver() -> Driver<Form, Ev> {
            Driver::with(
                Ratcn::new().focus(|form: &Form| &form.focus, Ev::Focus),
                60,
                12,
            )
        }

        fn render(
            driver: &mut Driver<Form, Ev>,
            form: &Form,
            content: fn(&mut DeclareCtx<'_, Form, Ev>),
        ) {
            let area = driver.area();
            driver.render(form, |ctx| {
                ctx.component(
                    "base",
                    Button::new("Base").on_press(|| Ev::BasePressed),
                    Rect::new(0, 0, 6, 1),
                );
                ctx.modal(
                    "dialog",
                    Dialog::new()
                        .on_dismiss(|| Ev::Dismissed)
                        .content(3, content),
                    area,
                );
            });
        }

        /// A focused field takes what it edits and lets the rest bubble, so
        /// Esc still dismisses the dialog; anything nobody handles stops at
        /// the modal, and a press on the base never reaches its button. A
        /// field that claimed Esc would keep every dialog it sits in open.
        #[test]
        fn esc_from_a_focused_field_dismisses_and_nothing_reaches_the_base() {
            let mut driver = driver();
            let form = Form {
                focus: FocusState::intent(["dialog", "name"]),
                ..Form::default()
            };
            render(&mut driver, &form, |ctx| {
                let area = ctx.area();
                ctx.component(
                    "name",
                    Input::new().value(|form: &Form| &form.name, |_| Ev::Edited),
                    Rect::new(area.x, area.y, area.width, 3),
                );
            });

            assert_eq!(
                driver.event(key(KeyCode::Esc), &form),
                EventResult::Emit(Ev::Dismissed)
            );
            let ctrl = Modifiers {
                ctrl: true,
                ..Modifiers::NONE
            };
            assert_eq!(
                driver.event(key_with(KeyCode::Char('s'), ctrl), &form),
                EventResult::Consumed,
                "an app hotkey does not cross an open modal"
            );
            for kind in [
                MouseKind::Down(MouseButton::Left),
                MouseKind::Up(MouseButton::Left),
            ] {
                assert_eq!(
                    driver.event(mouse(kind, 1, 0), &form),
                    EventResult::Consumed,
                    "a press on the base button is absorbed by the modal"
                );
            }
        }

        /// The innermost owner answers Esc first: an open tooltip closes
        /// before the dialog around it is dismissed.
        #[test]
        fn esc_closes_an_open_tooltip_before_it_dismisses_the_dialog() {
            let mut driver = driver();
            let mut form = Form {
                focus: FocusState::intent(["dialog", "tip", "go"]),
                tip_open: true,
                ..Form::default()
            };
            let frame = |driver: &mut Driver<Form, Ev>, form: &Form| {
                render(driver, form, |ctx| {
                    let area = ctx.area();
                    ctx.component(
                        "tip",
                        Tooltip::new("Tip")
                            .open(|form: &Form, _| form.tip_open, Ev::Tip)
                            .trigger(|ctx| {
                                let area = ctx.area();
                                ctx.component("go", Button::new("Go"), area);
                            }),
                        Rect::new(area.x, area.y, 6, 3),
                    );
                });
            };
            frame(&mut driver, &form);

            assert_eq!(
                driver.event(key(KeyCode::Esc), &form),
                EventResult::Emit(Ev::Tip(false))
            );
            form.tip_open = false;
            frame(&mut driver, &form);
            assert_eq!(
                driver.event(key(KeyCode::Esc), &form),
                EventResult::Emit(Ev::Dismissed)
            );
        }
    }

    /// The style picks the glyphs of the box. Left alone it is rounded, as
    /// everything that floats above the content is.
    #[test]
    fn the_style_picks_the_border_glyphs() {
        let state = State::default();
        let mut driver = Driver::<State, Msg>::new(60, 10);
        let area = driver.area();
        // The 48x5 box is centered in 60x10.
        let box_area = Rect::new(6, 3, 48, 5);

        for border in [BorderStyle::Rounded, BorderStyle::Single] {
            driver.render(&state, |ctx| {
                let mut dialog = Dialog::new().title("Confirm").description("Description");
                if border != BorderStyle::Rounded {
                    dialog = dialog.style(move |theme| DialogStyle {
                        border_style: border,
                        ..DialogStyle::from_theme(theme)
                    });
                }
                ctx.modal(ChildId::Static("dialog"), dialog, area);
            });
            assert_border(driver.buffer(), box_area, border);
        }
    }
}
