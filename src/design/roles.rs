//! Semantic roles shared by the host and its native views.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextRole {
    Primary, Secondary, Tertiary, Muted, OnSolidButton, Disabled, Placeholder, Link, LinkHover,
    Code, OnAccent, OnImmersive,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceRole { GroupCard, NestedCard, HoverSurface, ControlWell, ActivePill, Track, SelectedCard, Thumb, CodeBlock, QuoteBlock, Popup }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonRole { Glass, Icon, Ghost, Solid, Accent(AccentRole) }
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccentRole { Blue, Cyan, Mint, Green, Red, Pink, Purple, Orange }
