//! **Tailwind's `fill-current` / `stroke-current`.** Icons exported from Tailwind projects
//! carry these classes without the stylesheet that defines them; [`UTILITY_SHEET`] supplies
//! the two rules (`currentColor`), injected below the document's own CSS. Everything else of
//! CSS is `specular-svgstyle`'s.

/// Rules for Tailwind's paint utility classes, injected when the document mentions them.
pub(crate) const UTILITY_SHEET: &str =
    ".fill-current{fill:currentColor}.stroke-current{stroke:currentColor}";

/// Whether the document mentions a class [`UTILITY_SHEET`] defines.
pub(crate) fn uses_utilities(text: &[u8]) -> bool {
    memchr::memmem::find(text, b"-current").is_some()
}
