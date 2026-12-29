use gpui_kit::{HighlightStyle, ParentElement, SharedString, StyledText};
use std::ops::Range;

fn chinese_ranges(text: &str) -> Vec<Range<usize>> {
    let mut spans = Vec::new();
    let mut start = None;
    for (offset, ch) in text.char_indices() {
        let chinese = matches!(ch as u32,
            0x3000..=0x303f | 0x3400..=0x4dbf | 0x4e00..=0x9fff |
            0xf900..=0xfaff | 0xff01..=0xff60 | 0x20000..=0x323af);
        if chinese {
            start.get_or_insert(offset);
        } else if let Some(begin) = start.take() {
            spans.push(begin..offset);
        }
    }
    if let Some(begin) = start {
        spans.push(begin..text.len());
    }
    spans
}

pub(super) trait UiText: ParentElement + Sized {
    fn ui_text(self, value: impl Into<SharedString>) -> Self {
        let text = value.into();
        let ranges = chinese_ranges(&text);
        if ranges.is_empty() {
            return self.child(text);
        }
        // GPUI applies font overrides to complete runs. Split at script changes
        // without disturbing the parent color, weight, or text truncation.
        self.child(
            StyledText::new(text)
                .with_highlights(
                    ranges
                        .iter()
                        .cloned()
                        .map(|r| (r, HighlightStyle::default())),
                )
                .with_font_family_overrides(
                    ranges
                        .into_iter()
                        .map(|r| (r, crate::palette::chinese_family().into())),
                ),
        )
    }
}
impl<T: ParentElement> UiText for T {}

#[cfg(test)]
mod tests {
    #[test]
    fn mixed_labels_keep_latin_and_numbers() {
        let value = "迁移 Codex，剩余 85% · 2FA 验证码";
        let parts = super::chinese_ranges(value)
            .into_iter()
            .map(|r| &value[r])
            .collect::<Vec<_>>();
        assert_eq!(parts, ["迁移", "，剩余", "验证码"]);
        assert!(super::chinese_ranges("name@example.com 12:30").is_empty());
    }
}
