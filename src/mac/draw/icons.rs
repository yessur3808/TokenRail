//! Render the bundled silhouettes once per style and appearance, never per frame.
use super::*;
use std::{borrow::Cow, fmt::Write, sync::LazyLock};

// Each gradient stop is a pair of dark- and light-surface colors.
type Stops = Vec<[&'static str; 2]>;
static COLORS: LazyLock<HashMap<&'static str, Stops>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../icons/colors.json")).expect("model icon colors")
});

macro_rules! asset {
    ($name:literal) => {
        include_str!(concat!("../../../icons/", $name, ".svg"))
    };
}

fn template(id: &str) -> &'static str {
    match id {
        "openai" => asset!("openai"),
        "cursor" => asset!("cursor"),
        "antigravity" => asset!("antigravity-color"),
        "grok" => asset!("grok"),
        "claude" => asset!("claude"),
        "devin" => asset!("devin"),
        "gemini" => asset!("gemini"),
        "deepseek" => asset!("deepseek"),
        "kimi" => asset!("kimi"),
        "ollama" => asset!("ollama"),
        "perplexity" => asset!("perplexity"),
        _ => "",
    }
}

fn artwork(id: &str, light: bool, colored: bool) -> Cow<'static, str> {
    let svg = template(id);
    if id == "antigravity" {
        return svg.into();
    }
    let side = usize::from(light);
    let stops = if colored {
        COLORS.get(id).map(Vec::as_slice).unwrap_or_default()
    } else {
        &[]
    };
    let result = match stops {
        [] if !light => return svg.into(),
        [] => svg.replace("#ffffff", "#151922"),
        [color] => svg.replace("#ffffff", color[side]),
        _ => {
            let mut gradient = String::from(
                r#"<defs><linearGradient id="ink" x1="25%" y1="15%" x2="75%" y2="85%">"#,
            );
            for (i, color) in stops.iter().enumerate() {
                let offset = i * 100 / (stops.len() - 1);
                write!(
                    gradient,
                    r#"<stop offset="{offset}%" stop-color="{}"/>"#,
                    color[side]
                )
                .unwrap();
            }
            gradient.push_str("</linearGradient></defs><path");
            svg.replace("#ffffff", "url(#ink)")
                .replacen("<path", &gradient, 1)
        }
    };
    result.into()
}

#[derive(Default)]
pub struct Icons(HashMap<(&'static str, bool, bool), Retained<NSImage>>);

impl Icons {
    pub(super) fn draw(&mut self, name: &str, x: f64, y: f64, d: f64, alpha: f64, colored: bool) {
        if alpha <= 0.004 {
            return;
        }
        let (id, c) = provider(name);
        let key = (id, is_light(), colored);
        if !id.is_empty() && !self.0.contains_key(&key) {
            let svg = artwork(id, key.1, colored);
            let data = NSData::with_bytes(svg.as_bytes());
            if let Some(img) = NSImage::initWithData(NSImage::alloc(), &data) {
                self.0.insert(key, img);
            }
        }
        if let Some(img) = self.0.get(&key) {
            unsafe {
                img.drawInRect_fromRect_operation_fraction_respectFlipped_hints(
                    rect(x - d / 2.0, y - d / 2.0, d, d),
                    NSRect::ZERO,
                    NSCompositingOperation::SourceOver,
                    alpha.clamp(0.0, 1.0),
                    true,
                    None,
                )
            }
        } else {
            mid_a(
                &name.chars().take(1).collect::<String>().to_uppercase(),
                x,
                y,
                d * 0.86,
                c,
                alpha,
                d,
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_keeps_the_same_model_shapes_and_host_badges() {
        for id in [
            "claude",
            "openai",
            "gemini",
            "cursor",
            "deepseek",
            "devin",
            "grok",
            "kimi",
            "ollama",
            "perplexity",
        ] {
            let original = template(id);
            assert_eq!(artwork(id, false, false), original);
            assert_eq!(
                artwork(id, true, false),
                original.replace("#ffffff", "#151922")
            );
            let stops = &COLORS[id];
            assert!(!stops.is_empty());
            for light in [false, true] {
                let svg = artwork(id, light, true);
                assert!(!svg.contains("#ffffff"));
                assert_eq!(
                    svg.split_once("<path").unwrap().1,
                    original.split_once("<path").unwrap().1
                );
                for pair in stops {
                    assert!(svg.contains(pair[usize::from(light)]));
                }
            }
        }
        for light in [false, true] {
            assert_eq!(artwork("antigravity", light, true), template("antigravity"));
            assert_eq!(
                artwork("antigravity", light, false),
                template("antigravity")
            );
        }
    }
}
