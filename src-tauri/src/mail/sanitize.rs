use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SanitizedHtml {
    /// HTML limpo com imagens remotas (http/https/protocol-relative) bloqueadas.
    pub html_blocked: String,
    /// HTML limpo permitindo imagens remotas seguras (exibido após clique em "Mostrar imagens").
    pub html_with_images: String,
    /// Indica se o HTML original continha ao menos uma imagem remota bloqueada.
    pub has_remote_images: bool,
}

fn is_remote_url(value: &str) -> bool {
    let v = value.trim().to_ascii_lowercase();
    v.starts_with("http://") || v.starts_with("https://") || v.starts_with("//")
}

fn base_builder() -> ammonia::Builder<'static> {
    let mut builder = ammonia::Builder::default();
    let mut schemes = HashSet::new();
    schemes.insert("http");
    schemes.insert("https");
    schemes.insert("mailto");
    schemes.insert("cid");
    schemes.insert("data");
    builder.url_schemes(schemes);

    // Garante remoção de formulários/scripts/iframes/objetos, estilos perigosos e target em links.
    builder.rm_tags(["script", "style", "iframe", "object", "embed", "form", "input", "button"]);
    builder.rm_tag_attributes("a", ["target"]);
    builder.link_rel(Some("noopener noreferrer"));
    builder
}

/// Sanitiza HTML de e-mail com `ammonia`.
/// Gera duas versões: padrão com imagens remotas bloqueadas e versão liberada sob demanda.
pub fn sanitize_email_html(raw_html: &str) -> SanitizedHtml {
    let found_remote = Arc::new(AtomicBool::new(false));
    let found_remote_clone = Arc::clone(&found_remote);

    let mut blocked_builder = base_builder();
    blocked_builder.attribute_filter(move |element, attribute, value| {
        if element.eq_ignore_ascii_case("img")
            && (attribute.eq_ignore_ascii_case("src") || attribute.eq_ignore_ascii_case("srcset"))
        {
            if is_remote_url(value) {
                found_remote_clone.store(true, Ordering::SeqCst);
                return None;
            }
        }
        // Também bloqueia background remoto em tabelas antigas de e-mail.
        if attribute.eq_ignore_ascii_case("background") && is_remote_url(value) {
            found_remote_clone.store(true, Ordering::SeqCst);
            return None;
        }
        Some(Cow::Borrowed(value))
    });

    // Permite atributos comuns de layout de tabela em e-mails HTML (sem style inline inseguro).
    let mut extra_attrs: HashMap<&str, HashSet<&str>> = HashMap::new();
    extra_attrs.insert("img", HashSet::from(["alt", "title", "width", "height"]));
    blocked_builder.add_tag_attributes("img", ["alt", "title", "width", "height"]);

    let html_blocked = blocked_builder.clean(raw_html).to_string();

    let mut allowed_builder = base_builder();
    allowed_builder.add_tag_attributes("img", ["src", "alt", "title", "width", "height"]);
    let html_with_images = allowed_builder.clean(raw_html).to_string();

    SanitizedHtml {
        html_blocked,
        html_with_images,
        has_remote_images: found_remote.load(Ordering::SeqCst),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_scripts_iframes_and_event_handlers() {
        let dirty = r#"<p onclick="alert(1)">Olá</p><script>evil()</script><iframe src="https://x.com"></iframe><a href="javascript:alert(2)">clique</a>"#;
        let out = sanitize_email_html(dirty);

        assert!(!out.html_blocked.contains("<script"));
        assert!(!out.html_blocked.contains("evil()"));
        assert!(!out.html_blocked.contains("onclick"));
        assert!(!out.html_blocked.contains("<iframe"));
        assert!(!out.html_blocked.contains("javascript:"));
        assert!(out.html_blocked.contains("Olá"));
        assert!(!out.has_remote_images);
    }

    #[test]
    fn blocks_remote_images_by_default_and_preserves_for_opt_in() {
        let html = r#"<div><p>Segue o boleto.</p><img src="https://tracker.exemplo.com/pixel.png" alt="Logo"></div>"#;
        let out = sanitize_email_html(html);

        assert!(out.has_remote_images);
        assert!(!out.html_blocked.contains("https://tracker.exemplo.com/pixel.png"));
        assert!(out.html_with_images.contains("https://tracker.exemplo.com/pixel.png"));
        assert!(out.html_blocked.contains("Segue o boleto."));
    }

    #[test]
    fn blocks_protocol_relative_images() {
        let html = r#"<img src="//cdn.exemplo.com/banner.jpg" alt="Banner">"#;
        let out = sanitize_email_html(html);

        assert!(out.has_remote_images);
        assert!(!out.html_blocked.contains("cdn.exemplo.com"));
    }

    #[test]
    fn strips_target_attribute_from_links() {
        let html = r#"<a href="https://x" target="_blank">abrir</a>"#;
        let out = sanitize_email_html(html);

        assert!(!out.html_blocked.contains("target="));
        assert!(!out.html_with_images.contains("target="));
        assert!(out.html_blocked.contains(r#"href="https://x""#));
    }

    #[test]
    fn keeps_inline_data_uri_images_without_flagging_remote() {
        let html = r#"<img src="data:image/png;base64,iVBORw0KGgo=" alt="Carimbo">"#;
        let out = sanitize_email_html(html);

        assert!(!out.has_remote_images);
        assert!(out.html_blocked.contains("data:image/png;base64,iVBORw0KGgo="));
    }
}
