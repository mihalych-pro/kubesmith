//! Shared application and terminal color schemes.

/// A stable color scheme definition shared by the GUI, web shell and TUI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scheme {
    pub id: &'static str,
    pub name: &'static str,
    pub source: SchemeSource,
    pub mode: SchemeMode,
    pub background: &'static str,
    pub foreground: &'static str,
    pub card: &'static str,
    pub sidebar: &'static str,
    pub primary: &'static str,
    pub primary_fg: &'static str,
    pub muted_fg: &'static str,
    pub border: &'static str,
    pub warning: &'static str,
    pub destructive: &'static str,
    pub success: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchemeSource {
    Kubesmith,
    Termix,
}
impl SchemeSource {
    pub const fn word(self) -> &'static str {
        match self {
            Self::Kubesmith => "kubesmith",
            Self::Termix => "termix",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchemeMode {
    Light,
    Dark,
}
impl SchemeMode {
    pub const fn word(self) -> &'static str {
        match self {
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }
}

const fn kubesmith_dark() -> Scheme {
    Scheme {
        id: "kubesmith-dark",
        name: "kubesmith Dark",
        source: SchemeSource::Kubesmith,
        mode: SchemeMode::Dark,
        background: "#09090b",
        foreground: "#fafafa",
        card: "#18181b",
        sidebar: "#111113",
        primary: "#6366f1",
        primary_fg: "#ffffff",
        muted_fg: "#a1a1aa",
        border: "#27272a",
        warning: "#f59e0b",
        destructive: "#ef4444",
        success: Some("#22c55e"),
    }
}

const fn kubesmith_light() -> Scheme {
    Scheme {
        id: "kubesmith-light",
        name: "kubesmith Light",
        source: SchemeSource::Kubesmith,
        mode: SchemeMode::Light,
        background: "#ffffff",
        foreground: "#09090b",
        card: "#fafafa",
        sidebar: "#fafafa",
        primary: "#4f46e5",
        primary_fg: "#ffffff",
        muted_fg: "#71717a",
        border: "#e4e4e7",
        warning: "#d97706",
        destructive: "#dc2626",
        success: Some("#16a34a"),
    }
}

macro_rules! scheme {
    ($id:literal, $name:literal, $mode:ident, $bg:literal, $fg:literal, $card:literal, $sidebar:literal, $primary:literal, $primary_fg:literal, $muted:literal, $border:literal, $warning:literal, $destructive:literal) => {
        Scheme {
            id: $id,
            name: $name,
            source: SchemeSource::Termix,
            mode: SchemeMode::$mode,
            background: $bg,
            foreground: $fg,
            card: $card,
            sidebar: $sidebar,
            primary: $primary,
            primary_fg: $primary_fg,
            muted_fg: $muted,
            border: $border,
            warning: $warning,
            destructive: $destructive,
            success: None,
        }
    };
}

const fn with_success(mut scheme: Scheme, success: &'static str) -> Scheme {
    scheme.success = Some(success);
    scheme
}

pub static SCHEMES: [Scheme; 15] = [
    kubesmith_dark(),
    kubesmith_light(),
    scheme!(
        "dark",
        "Classic Dark",
        Dark,
        "#0c0d0b",
        "#fafafa",
        "#181917",
        "#141513",
        "#e5e5e5",
        "#181917",
        "#a4a4a4",
        "#292a28",
        "#f3ca3e",
        "#ff6467"
    ),
    scheme!(
        "catppuccin",
        "Catppuccin",
        Dark,
        "#1e1e2e",
        "#cdd6f4",
        "#202235",
        "#181825",
        "#89b4fa",
        "#1e1e2e",
        "#b8c0e0",
        "#3a3c4e",
        "#f9e2af",
        "#f38ba8"
    ),
    scheme!(
        "dracula", "Dracula", Dark, "#282a36", "#f8f8f2", "#2d303d", "#21222c", "#8be9fd",
        "#282a36", "#a8b3d9", "#3f4353", "#f1fa8c", "#ff5555"
    ),
    scheme!(
        "gruvbox", "Gruvbox", Dark, "#282828", "#ebdbb2", "#32302f", "#1d2021", "#fabd2f",
        "#282828", "#c4b59d", "#44413d", "#fabd2f", "#fb4934"
    ),
    scheme!(
        "nord", "Nord", Dark, "#2e3440", "#eceff4", "#353c4a", "#2a303b", "#88c0d0", "#2e3440",
        "#b4c0d4", "#464d5b", "#ebcb8b", "#bf616a"
    ),
    scheme!(
        "one-dark", "One Dark", Dark, "#282c34", "#abb2bf", "#2f343d", "#21252b", "#61afef",
        "#282c34", "#9aa3b2", "#3d414b", "#e5c07b", "#e06c75"
    ),
    scheme!(
        "solarized",
        "Solarized",
        Dark,
        "#002b36",
        "#b7c4c4",
        "#073642",
        "#073642",
        "#268bd2",
        "#002b36",
        "#9fb3b3",
        "#20464f",
        "#b58900",
        "#dc322f"
    ),
    scheme!(
        "tokyo-night",
        "Tokyo Night",
        Dark,
        "#1a1b26",
        "#c0caf5",
        "#1f2335",
        "#16161e",
        "#7aa2f7",
        "#1a1b26",
        "#8b93bd",
        "#313344",
        "#e0af68",
        "#f7768e"
    ),
    with_success(
        scheme!(
            "colorblind-dark",
            "Colorblind Dark",
            Dark,
            "#0c0d0b",
            "#fafafa",
            "#181917",
            "#141513",
            "#e5e5e5",
            "#181917",
            "#a4a4a4",
            "#292a28",
            "#f0e442",
            "#e8641b"
        ),
        "#56b4e9",
    ),
    with_success(
        scheme!(
            "high-contrast-dark",
            "High Contrast Dark",
            Dark,
            "#000000",
            "#ffffff",
            "#0a0a0a",
            "#000000",
            "#ffffff",
            "#000000",
            "#d4d4d4",
            "#9a9a9a",
            "#ffb000",
            "#ff6b6b"
        ),
        "#4dff7c",
    ),
    scheme!(
        "light",
        "Classic Light",
        Light,
        "#ffffff",
        "#111210",
        "#ffffff",
        "#fafafa",
        "#181917",
        "#fafafa",
        "#525252",
        "#e5e5e5",
        "#eab305",
        "#e7000b"
    ),
    with_success(
        scheme!(
            "colorblind-light",
            "Colorblind Light",
            Light,
            "#ffffff",
            "#111210",
            "#ffffff",
            "#fafafa",
            "#181917",
            "#fafafa",
            "#525252",
            "#e5e5e5",
            "#e69f00",
            "#b83c00"
        ),
        "#0072b2",
    ),
    with_success(
        scheme!(
            "high-contrast-light",
            "High Contrast Light",
            Light,
            "#ffffff",
            "#000000",
            "#ffffff",
            "#ffffff",
            "#000000",
            "#ffffff",
            "#3d3d3d",
            "#595959",
            "#8a4b00",
            "#b00020"
        ),
        "#006b2e",
    ),
];

pub fn schemes() -> &'static [Scheme] {
    &SCHEMES
}

pub fn find_scheme(id: &str) -> Option<&'static Scheme> {
    SCHEMES.iter().find(|scheme| scheme.id == id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_has_stable_unique_ids_and_both_sources() {
        assert_eq!(SCHEMES.len(), 15);
        for (index, scheme) in SCHEMES.iter().enumerate() {
            assert!(find_scheme(scheme.id).is_some());
            assert!(SCHEMES[..index].iter().all(|other| other.id != scheme.id));
        }
        assert_eq!(
            SCHEMES
                .iter()
                .filter(|s| s.source == SchemeSource::Kubesmith)
                .count(),
            2
        );
        assert_eq!(
            SCHEMES
                .iter()
                .filter(|s| s.source == SchemeSource::Termix)
                .count(),
            13
        );
    }
}
