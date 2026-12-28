use std::env;

use axum::{
    Router,
    extract::State,
    http::HeaderMap,
    middleware,
    response::{Html, IntoResponse, Redirect, Response},
    routing::get,
};
use tower_http::{
    compression::{CompressionLayer, predicate::NotForContentType},
    services::{ServeDir, ServeFile},
};

use crate::state::AppState;

mod public_ssr;

#[cfg(test)]
pub(in crate::web) async fn render_public_page_for_test(
    state: &AppState,
    dashboard_index: &std::path::Path,
    pricing: bool,
) -> Response {
    let ssr = public_ssr::PublicSsrService::new(dashboard_index.to_path_buf());
    let mut headers = HeaderMap::new();
    headers.insert(
        axum::http::header::HOST,
        axum::http::HeaderValue::from_static("niu.io"),
    );
    let page = if pricing {
        public_ssr::PublicSsrPage::Pricing
    } else {
        public_ssr::PublicSsrPage::Models
    };
    ssr.render(state, &headers, page).await
}

pub fn router() -> Router<AppState> {
    let site_dir = env::var("NIU_SITE_DIR")
        .ok()
        .filter(|value| !value.trim().is_empty());
    let catalog_dir =
        env::var("NIU_CATALOG_DIR").unwrap_or_else(|_| "apps/catalog/dist".to_owned());
    let docs_dir = env::var("NIU_DOCS_DIR").unwrap_or_else(|_| "apps/docs/dist".to_owned());
    let dashboard_dir =
        env::var("NIU_DASHBOARD_DIR").unwrap_or_else(|_| "apps/dashboard/dist".to_owned());
    let ssr = public_ssr::PublicSsrService::new(format!("{dashboard_dir}/index.html"));
    let ssr_pricing = ssr.clone();
    let ssr_pricing_slash = ssr.clone();
    let ssr_models = ssr.clone();
    let ssr_models_slash = ssr;

    let ssr_routes: Router<AppState> = Router::new()
        .route(
            "/pricing",
            get(move |state: State<AppState>, headers: HeaderMap| {
                let ssr = ssr_pricing.clone();
                async move { public_ssr::serve_pricing(state, headers, ssr).await }
            }),
        )
        .route(
            "/pricing/",
            get(move |state: State<AppState>, headers: HeaderMap| {
                let ssr = ssr_pricing_slash.clone();
                async move { public_ssr::serve_pricing(state, headers, ssr).await }
            }),
        )
        .route(
            "/models",
            get(move |state: State<AppState>, headers: HeaderMap| {
                let ssr = ssr_models.clone();
                async move { public_ssr::serve_models(state, headers, ssr).await }
            }),
        )
        .route(
            "/models/",
            get(move |state: State<AppState>, headers: HeaderMap| {
                let ssr = ssr_models_slash.clone();
                async move { public_ssr::serve_models(state, headers, ssr).await }
            }),
        );

    from_directories_with_public_overrides(
        site_dir.as_deref(),
        &catalog_dir,
        &docs_dir,
        &dashboard_dir,
        Some(ssr_routes),
    )
}

// Canonicalize public directory entries without losing filters or login return context.
async fn canonical_public_root(uri: axum::http::Uri) -> Redirect {
    let mut destination = format!("{}/", uri.path());
    if let Some(query) = uri.query() {
        destination.push('?');
        destination.push_str(query);
    }
    Redirect::permanent(&destination)
}

async fn redirect_legacy_help(uri: axum::http::Uri) -> Redirect {
    let article = uri
        .path()
        .strip_prefix("/help")
        .unwrap_or_default()
        .trim_start_matches('/');
    let article = match article.trim_end_matches('/') {
        "api" | "api/rest" => "api/explorer/",
        _ => article,
    };
    let mut destination = format!("/docs/{article}");
    if let Some(query) = uri.query() {
        destination.push('?');
        destination.push_str(query);
    }
    Redirect::permanent(&destination)
}

#[cfg(test)]
fn from_directories<S: Clone + Send + Sync + 'static>(
    site_dir: Option<&str>,
    catalog_dir: &str,
    docs_dir: &str,
    dashboard_dir: &str,
) -> Router<S> {
    from_directories_with_public_overrides(site_dir, catalog_dir, docs_dir, dashboard_dir, None)
}

fn from_directories_with_public_overrides<S: Clone + Send + Sync + 'static>(
    site_dir: Option<&str>,
    catalog_dir: &str,
    docs_dir: &str,
    dashboard_dir: &str,
    public_ssr_routes: Option<Router<S>>,
) -> Router<S> {
    let dashboard_index = format!("{dashboard_dir}/index.html");

    let docs = Router::new().fallback_service(
        ServeDir::new(docs_dir).not_found_service(ServeFile::new(format!("{docs_dir}/404.html"))),
    );
    let workspaces = Router::new().fallback_service(
        ServeDir::new(dashboard_dir).fallback(ServeFile::new(dashboard_index.clone())),
    );

    let mut app = Router::new()
        // Directory entries must survive a browser reload just like scoped workspace pages.
        .route_service("/workspaces", ServeFile::new(dashboard_index.clone()))
        .route_service("/workspaces/", ServeFile::new(dashboard_index.clone()))
        .route("/help", get(redirect_legacy_help))
        .route("/help/", get(redirect_legacy_help))
        .route("/help/{*article}", get(redirect_legacy_help))
        .route("/zh/docs", get(redirect_zh_docs))
        .route("/zh/docs/", get(redirect_zh_docs))
        .route("/zh/docs/{*article}", get(redirect_zh_docs));
    for path in [
        "/login",
        "/privacy",
        "/terms",
        "/admin/filters",
        "/register",
        "/reset-password",
        "/connect",
        "/setup",
        "/admin",
        "/admin/reports",
        "/admin/balances",
        "/admin/routing",
        "/admin/pools",
        "/admin/audit",
        "/admin/incidents",
        "/admin/model-pools",
        "/admin/financial-reports",
        "/admin/account-balances",
        "/admin/payment-gateways",
        // Historical page URLs still load the dashboard for client redirects.
        "/admin/route-pools",
        "/admin/commercial",
        "/admin/customer-accounts",
        "/admin/pricing",
        "/admin/audit-logs",
        "/admin/branding",
        "/admin/payments",
        "/chat",
    ] {
        let slash_path = format!("{path}/");
        app = app
            .route_service(path, ServeFile::new(dashboard_index.clone()))
            .route_service(&slash_path, ServeFile::new(dashboard_index.clone()));
    }
    for prefix in [
        "/admin/customers",
        "/admin/registrations",
        "/admin/requests",
        "/admin/settings",
        "/admin/providers",
        "/admin/suppliers",
        "/generations",
        "/invite",
        "/settings",
        "/providers",
        "/suppliers",
        "/supplier-accounts",
        "/activity",
    ] {
        let slash_prefix = format!("{prefix}/");
        app = app
            .route_service(prefix, ServeFile::new(dashboard_index.clone()))
            .route_service(&slash_prefix, ServeFile::new(dashboard_index.clone()))
            .nest(
                prefix,
                Router::new().fallback_service(ServeFile::new(dashboard_index.clone())),
            );
    }
    if let Some(ssr_routes) = public_ssr_routes {
        app = app
            .merge(ssr_routes)
            .nest(
                "/models",
                Router::new().fallback_service(ServeFile::new(dashboard_index.clone())),
            )
            .nest(
                "/pricing",
                Router::new().fallback_service(ServeFile::new(dashboard_index.clone())),
            );
    } else {
        for prefix in ["/models", "/pricing"] {
            let slash_prefix = format!("{prefix}/");
            app = app
                .route_service(prefix, ServeFile::new(dashboard_index.clone()))
                .route_service(&slash_prefix, ServeFile::new(dashboard_index.clone()))
                .nest(
                    prefix,
                    Router::new().fallback_service(ServeFile::new(dashboard_index.clone())),
                );
        }
    }
    let app = app
        .route_service("/llms.txt", ServeFile::new(format!("{docs_dir}/llms.txt")))
        .route_service("/docs/", ServeFile::new(format!("{docs_dir}/index.html")))
        .nest_service(
            "/_catalog",
            ServeDir::new(format!("{catalog_dir}/_catalog")),
        )
        .nest_service(
            "/catalog-assets",
            ServeDir::new(format!("{catalog_dir}/catalog-assets")),
        )
        .nest_service("/assets", ServeDir::new(format!("{dashboard_dir}/assets")))
        .nest("/docs", docs)
        .nest("/workspaces", workspaces);

    // Marketing is a separately built artifact. Never use it as a catch-all:
    // it must not capture product routes, API failures, or workspace deep links.
    let app = match site_dir {
        Some(directory) => app
            .route("/blog", get(canonical_public_root))
            .route("/compare", get(canonical_public_root))
            .route(
                "/docs/compare/",
                get(|| async { Redirect::permanent("/compare/") }),
            )
            .route(
                "/docs/compare/new-api/",
                get(|| async { Redirect::permanent("/compare/new-api/") }),
            )
            .route(
                "/docs/compare/openrouter/",
                get(|| async { Redirect::permanent("/compare/openrouter/") }),
            )
            .route_service(
                "/compare/",
                ServeFile::new(format!("{directory}/compare/index.html")),
            )
            .nest(
                "/compare",
                Router::new().fallback_service(ServeDir::new(format!("{directory}/compare"))),
            )
            .route_service(
                "/blog/",
                ServeFile::new(format!("{directory}/blog/index.html")),
            )
            .nest(
                "/blog",
                Router::new().fallback_service(ServeDir::new(format!("{directory}/blog"))),
            )
            .route_service("/", ServeFile::new(format!("{directory}/index.html")))
            .route_service(
                "/favicon.ico",
                ServeFile::new(format!("{directory}/favicon.ico")),
            )
            .route_service(
                "/robots.txt",
                ServeFile::new(format!("{directory}/robots.txt")),
            )
            .route_service(
                "/sitemap.xml",
                ServeFile::new(format!("{directory}/sitemap.xml")),
            )
            .nest_service("/_astro", ServeDir::new(format!("{directory}/_astro")))
            .nest_service(
                "/site-assets",
                ServeDir::new(format!("{directory}/site-assets")),
            )
            .merge(
                if std::path::Path::new(&directory)
                    .join("zh/index.html")
                    .is_file()
                {
                    Router::new()
                        .route_service("/zh/", ServeFile::new(format!("{directory}/zh/index.html")))
                        .nest(
                            "/zh",
                            Router::new()
                                .fallback_service(ServeDir::new(format!("{directory}/zh"))),
                        )
                } else {
                    Router::new()
                        .route("/zh", get(redirect_zh_root))
                        .route("/zh/", get(redirect_zh_root))
                },
            ),
        None => app
            .route("/zh", get(redirect_zh_root))
            .route("/zh/", get(redirect_zh_root))
            .route(
                "/compare",
                get(|| async { Redirect::temporary("/docs/compare/") }),
            )
            .route(
                "/compare/",
                get(|| async { Redirect::temporary("/docs/compare/") }),
            )
            .route(
                "/compare/new-api/",
                get(|| async { Redirect::temporary("/docs/compare/new-api/") }),
            )
            .route(
                "/compare/openrouter/",
                get(|| async { Redirect::temporary("/docs/compare/openrouter/") }),
            )
            .route("/", get(default_workspace))
            .route_service(
                "/favicon.ico",
                ServeFile::new(format!("{catalog_dir}/favicon.ico")),
            ),
    };
    app.fallback(missing_page)
        .layer(middleware::from_fn(static_cache_headers))
        .layer(
            CompressionLayer::new()
                .compress_when(NotForContentType::const_new("text/event-stream")),
        )
}

async fn missing_page(request: axum::extract::Request) -> Response {
    use axum::http::{Method, StatusCode, header};
    let accepts_html = request
        .headers()
        .get_all(header::ACCEPT)
        .iter()
        .any(|value| {
            value.to_str().unwrap_or_default().split(',').any(|entry| {
                entry
                    .split(';')
                    .next()
                    .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("text/html"))
            })
        });
    let path = request.uri().path();
    let namespace = path
        .trim_start_matches('/')
        .split('/')
        .next()
        .unwrap_or_default();
    let machine_route = matches!(
        namespace,
        "api" | "admin-api" | "v1" | "v1beta" | "enterprise" | "plugins" | "assets"
    );
    if request.method() == Method::GET
        && accepts_html
        && !machine_route
        && std::path::Path::new(path).extension().is_none()
    {
        (
            StatusCode::NOT_FOUND,
            [(header::VARY, "Accept")],
            Html(include_str!("static_site/not-found.html")),
        )
            .into_response()
    } else {
        (StatusCode::NOT_FOUND, [(header::VARY, "Accept")]).into_response()
    }
}

fn is_known_workspace_subpath(path: &str) -> bool {
    let Some(rest) = path.strip_prefix("/workspaces/") else {
        return true;
    };
    let trimmed = rest.trim_matches('/');
    if trimmed.is_empty() {
        return true;
    }
    let mut segments = trimmed.split('/');
    let _workspace = segments.next();
    let Some(section) = segments.next() else {
        return true;
    };
    matches!(
        section,
        "models"
            | "providers-admin"
            | "vendors"
            | "provider-capabilities"
            | "video"
            | "assets"
            | "routing"
            | "pools"
            | "evaluations"
            | "events"
            | "keys"
            | "organization"
            | "settings"
            | "users"
            | "operators"
            | "guardrails"
            | "billing"
            | "usage"
            | "activity"
            | "library"
            | "executions"
            | "costs"
            | "playground"
            | "subscriptions"
    )
}

const DASHBOARD_CSP_REPORT_ONLY: &str = "default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob: https:; media-src 'self' data: blob: https:; font-src 'self' data:; connect-src 'self' https:; frame-ancestors 'none'; base-uri 'self'; form-action 'self'";

async fn static_cache_headers(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    let path = request.uri().path().to_owned();
    let is_immutable_asset = path.starts_with("/_astro/")
        || path.starts_with("/assets/")
        || path.starts_with("/_catalog/");
    let is_static_asset = is_immutable_asset
        || path.starts_with("/catalog-assets/")
        || path.starts_with("/site-assets/");
    let unknown_workspace_route = !is_known_workspace_subpath(&path);
    let mut response = next.run(request).await;
    if unknown_workspace_route && response.status() == axum::http::StatusCode::OK {
        *response.status_mut() = axum::http::StatusCode::NOT_FOUND;
    }
    if response
        .headers()
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("text/html"))
    {
        // Entry documents reference versioned assets; always revalidate after a release.
        let headers = response.headers_mut();
        headers.insert(
            axum::http::header::CACHE_CONTROL,
            axum::http::HeaderValue::from_static("no-cache"),
        );
        headers.insert(
            axum::http::header::X_CONTENT_TYPE_OPTIONS,
            axum::http::HeaderValue::from_static("nosniff"),
        );
        headers.insert(
            axum::http::header::X_FRAME_OPTIONS,
            axum::http::HeaderValue::from_static("DENY"),
        );
        headers.insert(
            axum::http::header::CONTENT_SECURITY_POLICY,
            axum::http::HeaderValue::from_static("frame-ancestors 'none'"),
        );
        headers.insert(
            axum::http::header::REFERRER_POLICY,
            axum::http::HeaderValue::from_static("strict-origin-when-cross-origin"),
        );
        headers.insert(
            axum::http::header::HeaderName::from_static("permissions-policy"),
            axum::http::HeaderValue::from_static(
                "camera=(), microphone=(), geolocation=(), payment=()",
            ),
        );
        headers.insert(
            axum::http::header::HeaderName::from_static("content-security-policy-report-only"),
            axum::http::HeaderValue::from_static(DASHBOARD_CSP_REPORT_ONLY),
        );
    } else if is_immutable_asset && response.status().is_success() {
        response
            .headers_mut()
            .entry(axum::http::header::CACHE_CONTROL)
            .or_insert(axum::http::HeaderValue::from_static(
                "public, max-age=31536000, immutable",
            ));
    } else if is_static_asset && response.status().is_success() {
        response
            .headers_mut()
            .entry(axum::http::header::CACHE_CONTROL)
            .or_insert(axum::http::HeaderValue::from_static("public, max-age=3600"));
    }
    response
}

#[cfg(test)]
mod tests;

async fn default_workspace() -> Redirect {
    Redirect::temporary("/workspaces/default/")
}

async fn redirect_zh_root() -> Redirect {
    Redirect::temporary("/")
}

async fn redirect_zh_docs(uri: axum::http::Uri) -> Redirect {
    let raw_path = uri.path();
    let stripped = raw_path.strip_prefix("/zh").unwrap_or(raw_path);
    let normalized = if stripped == "/docs" {
        "/docs/"
    } else {
        stripped
    };
    let is_raw_asset = normalized.ends_with(".md")
        || normalized.ends_with(".json")
        || normalized.ends_with(".txt")
        || normalized.ends_with(".xml");
    let query = uri.query();
    let destination = if is_raw_asset {
        match query {
            Some(q) => format!("{normalized}?{q}"),
            None => normalized.to_string(),
        }
    } else {
        match query {
            Some(q) if q.split('&').any(|pair| pair.starts_with("lang=")) => {
                format!("{normalized}?{q}")
            }
            Some(q) if !q.is_empty() => format!("{normalized}?{q}&lang=zh-CN"),
            _ => format!("{normalized}?lang=zh-CN"),
        }
    };
    Redirect::temporary(&destination)
}
