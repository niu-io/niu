use std::{fs, path::PathBuf};

use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use http_body_util::BodyExt;
use tower::ServiceExt;
use uuid::Uuid;

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("niu-domain-{}", Uuid::new_v4()));
        for (file, content) in [
            ("website/index.html", "marketing"),
            ("website/compare/index.html", "comparison overview"),
            ("website/compare/new-api/index.html", "new api comparison"),
            ("website/models/index.html", "must not shadow catalog"),
            ("website/docs/index.html", "must not shadow docs"),
            (
                "website/workspaces/default/index.html",
                "must not shadow dashboard",
            ),
            ("website/api/v1/missing", "must not shadow APIs"),
            ("website/site-assets/brand.png", "marketing image"),
            ("website/_astro/style.css", "marketing CSS"),
            ("website/robots.txt", "marketing robots"),
            ("website/sitemap.xml", "marketing sitemap"),
            ("website/favicon.ico", "marketing favicon"),
            ("catalog/models/index.html", "public catalog"),
            ("catalog/catalog-assets/models.js", "catalog script"),
            ("catalog/_catalog/style.css", "catalog CSS"),
            ("catalog/favicon.ico", "community favicon"),
            ("dashboard/index.html", "workspace shell"),
            ("dashboard/assets/app.js", "workspace script"),
            ("docs/index.html", "public docs"),
            ("docs/llms.txt", "llms index"),
            ("docs/getting-started/index.html", "getting started"),
            ("docs/404.html", "docs missing"),
        ] {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        Self(root)
    }

    fn router(&self, marketing: bool) -> Router {
        let website = self.0.join("website");
        super::from_directories(
            marketing.then(|| website.to_str().unwrap()),
            self.0.join("catalog").to_str().unwrap(),
            self.0.join("docs").to_str().unwrap(),
            self.0.join("dashboard").to_str().unwrap(),
        )
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

async fn body(app: &Router, path: &str, status: StatusCode) -> String {
    let response = app
        .clone()
        .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), status, "{path}");
    String::from_utf8(
        response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
    .unwrap()
}

#[tokio::test]
async fn separate_artifacts_share_one_origin_without_route_or_asset_collisions() {
    let fixture = Fixture::new();
    let app = fixture.router(true);
    for (path, expected) in [
        ("/", "marketing"),
        ("/compare/", "comparison overview"),
        ("/compare/new-api/", "new api comparison"),
        ("/models/", "workspace shell"),
        ("/models", "workspace shell"),
        ("/models/openai/example", "workspace shell"),
        ("/pricing", "workspace shell"),
        ("/pricing/", "workspace shell"),
        ("/docs/", "public docs"),
        ("/llms.txt", "llms index"),
        ("/docs/llms.txt", "llms index"),
        ("/login", "workspace shell"),
        ("/login/", "workspace shell"),
        ("/setup", "workspace shell"),
        ("/setup/", "workspace shell"),
        ("/admin", "workspace shell"),
        ("/admin/", "workspace shell"),
        ("/admin/reports", "workspace shell"),
        ("/admin/reports/", "workspace shell"),
        ("/admin/balances", "workspace shell"),
        ("/admin/balances/", "workspace shell"),
        ("/admin/routing", "workspace shell"),
        ("/admin/routing/", "workspace shell"),
        ("/admin/pools", "workspace shell"),
        ("/admin/pools/", "workspace shell"),
        ("/admin/audit", "workspace shell"),
        ("/admin/audit/", "workspace shell"),
        ("/admin/incidents", "workspace shell"),
        ("/admin/incidents/", "workspace shell"),
        ("/admin/model-pools", "workspace shell"),
        ("/admin/model-pools/", "workspace shell"),
        ("/admin/financial-reports", "workspace shell"),
        ("/admin/financial-reports/", "workspace shell"),
        ("/admin/account-balances", "workspace shell"),
        ("/admin/account-balances/", "workspace shell"),
        ("/admin/payment-gateways", "workspace shell"),
        ("/admin/payment-gateways/", "workspace shell"),
        ("/admin/commercial", "workspace shell"),
        ("/admin/commercial/", "workspace shell"),
        ("/admin/customer-accounts", "workspace shell"),
        ("/admin/customer-accounts/", "workspace shell"),
        ("/admin/pricing", "workspace shell"),
        ("/admin/pricing/", "workspace shell"),
        ("/admin/audit-logs", "workspace shell"),
        ("/admin/audit-logs/", "workspace shell"),
        ("/admin/branding", "workspace shell"),
        ("/admin/branding/", "workspace shell"),
        ("/admin/payments", "workspace shell"),
        ("/admin/payments/", "workspace shell"),
        ("/admin/route-pools", "workspace shell"),
        ("/admin/route-pools/", "workspace shell"),
        ("/admin/providers", "workspace shell"),
        ("/admin/providers/", "workspace shell"),
        ("/admin/providers/models", "workspace shell"),
        ("/admin/providers/models/", "workspace shell"),
        ("/admin/suppliers", "workspace shell"),
        ("/admin/suppliers/", "workspace shell"),
        ("/admin/suppliers/models", "workspace shell"),
        ("/admin/suppliers/models/", "workspace shell"),
        ("/settings", "workspace shell"),
        ("/settings/", "workspace shell"),
        ("/settings/billing", "workspace shell"),
        ("/settings/billing/", "workspace shell"),
        ("/generations", "workspace shell"),
        ("/generations/", "workspace shell"),
        ("/generations/chat-1007", "workspace shell"),
        ("/generations/video-1001", "workspace shell"),
        ("/generations/runs/run-1001", "workspace shell"),
        ("/generations?mode=video&new=1", "workspace shell"),
        ("/generations/?mode=video&new=1", "workspace shell"),
        ("/invite/niu_invite_example", "workspace shell"),
        ("/supplier-accounts", "workspace shell"),
        ("/supplier-accounts/manage/models", "workspace shell"),
        ("/chat", "workspace shell"),
        ("/chat/", "workspace shell"),
        ("/activity", "workspace shell"),
        ("/activity/", "workspace shell"),
        ("/activity/logs", "workspace shell"),
        ("/activity/logs/", "workspace shell"),
        ("/suppliers", "workspace shell"),
        ("/suppliers/", "workspace shell"),
        ("/suppliers/manage/models", "workspace shell"),
        ("/suppliers/manage/models/", "workspace shell"),
        ("/providers", "workspace shell"),
        ("/providers/", "workspace shell"),
        ("/providers/manage/models", "workspace shell"),
        ("/providers/manage/models/", "workspace shell"),
        ("/workspaces", "workspace shell"),
        ("/workspaces/", "workspace shell"),
        ("/workspaces/default/", "workspace shell"),
        ("/workspaces/default/operators", "workspace shell"),
        ("/workspaces/default/operators/", "workspace shell"),
        ("/site-assets/brand.png", "marketing image"),
        ("/_astro/style.css", "marketing CSS"),
        ("/catalog-assets/models.js", "catalog script"),
        ("/_catalog/style.css", "catalog CSS"),
        ("/assets/app.js", "workspace script"),
        ("/robots.txt", "marketing robots"),
        ("/sitemap.xml", "marketing sitemap"),
        ("/favicon.ico", "marketing favicon"),
    ] {
        assert_eq!(body(&app, path, StatusCode::OK).await, expected);
    }
    for path in [
        "/api/v1/missing",
        "/v1/missing",
        "/enterprise/api/v1/missing",
        "/missing",
        "/site-assets/missing",
    ] {
        body(&app, path, StatusCode::NOT_FOUND).await;
    }
    assert_eq!(
        body(&app, "/docs/missing", StatusCode::NOT_FOUND).await,
        "docs missing"
    );
}

#[tokio::test]
async fn legacy_help_redirects_to_standalone_docs() {
    let fixture = Fixture::new();
    let app = fixture.router(false);
    for (path, destination) in [
        ("/help", "/docs/"),
        ("/help/?search=1", "/docs/?search=1"),
        (
            "/help/getting-started/?q=a%20b",
            "/docs/getting-started/?q=a%20b",
        ),
        ("/help/install.md", "/docs/install.md"),
        ("/help/help/article/", "/docs/help/article/"),
        ("/help/api/", "/docs/api/explorer/"),
        ("/help/api/rest", "/docs/api/explorer/"),
        ("/help/api/rest/listmodels/", "/docs/api/rest/listmodels/"),
    ] {
        let response = app
            .clone()
            .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::PERMANENT_REDIRECT, "{path}");
        assert_eq!(response.headers()["location"], destination);
    }
}

#[tokio::test]
async fn community_build_does_not_require_marketing_artifacts() {
    let fixture = Fixture::new();
    let app = fixture.router(false);
    let response = app
        .clone()
        .oneshot(Request::builder().uri("/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::TEMPORARY_REDIRECT);
    assert_eq!(response.headers()["location"], "/workspaces/default/");
    assert_eq!(
        body(&app, "/models/", StatusCode::OK).await,
        "workspace shell"
    );
    assert_eq!(
        body(&app, "/favicon.ico", StatusCode::OK).await,
        "community favicon"
    );
    assert_eq!(body(&app, "/llms.txt", StatusCode::OK).await, "llms index");
    for (path, target) in [
        ("/compare/", "/docs/compare/"),
        ("/compare/new-api/", "/docs/compare/new-api/"),
        ("/compare/openrouter/", "/docs/compare/openrouter/"),
    ] {
        let response = app
            .clone()
            .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::TEMPORARY_REDIRECT);
        assert_eq!(response.headers()["location"], target);
    }
    body(&app, "/site-assets/brand.png", StatusCode::NOT_FOUND).await;
    body(&app, "/_astro/style.css", StatusCode::NOT_FOUND).await;
}

#[tokio::test]
async fn dashboard_entry_documents_require_revalidation() {
    let fixture = Fixture::new();
    let app = fixture.router(false);
    for path in [
        "/generations",
        "/generations/",
        "/generations?mode=video&new=1",
        "/chat",
        "/chat/",
        "/activity",
        "/activity/",
        "/activity/logs",
        "/activity/logs/",
        "/login",
        "/login/",
        "/setup",
        "/setup/",
        "/admin",
        "/admin/",
        "/admin/reports",
        "/admin/reports/",
        "/admin/balances",
        "/admin/balances/",
        "/admin/routing",
        "/admin/routing/",
        "/admin/pools",
        "/admin/pools/",
        "/admin/payments",
        "/admin/payments/",
        "/admin/audit",
        "/admin/audit/",
        "/admin/incidents",
        "/admin/incidents/",
        "/admin/model-pools",
        "/admin/model-pools/",
        "/admin/financial-reports",
        "/admin/financial-reports/",
        "/admin/account-balances",
        "/admin/account-balances/",
        "/admin/payment-gateways",
        "/admin/payment-gateways/",
        "/admin/route-pools",
        "/admin/route-pools/",
        "/admin/providers",
        "/admin/providers/",
        "/admin/suppliers",
        "/admin/suppliers/",
        "/settings",
        "/settings/",
        "/settings/billing",
        "/settings/billing/",
        "/providers",
        "/providers/",
        "/suppliers",
        "/suppliers/",
        "/workspaces/",
        "/workspaces/default/",
    ] {
        let response = app
            .clone()
            .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        assert_eq!(response.headers()["cache-control"], "no-cache", "{path}");
        assert_eq!(
            response.headers()["x-content-type-options"],
            "nosniff",
            "{path}"
        );
        assert_eq!(response.headers()["x-frame-options"], "DENY", "{path}");
        assert_eq!(
            response.headers()["referrer-policy"],
            "strict-origin-when-cross-origin",
            "{path}"
        );
        assert!(
            response.headers()["permissions-policy"]
                .to_str()
                .unwrap()
                .contains("camera=()"),
            "{path}"
        );
        assert!(
            response.headers()["content-security-policy-report-only"]
                .to_str()
                .unwrap()
                .contains("frame-ancestors 'none'"),
            "{path}"
        );
    }
    for unknown_workspace_path in [
        "/workspaces/default/nonexistent",
        "/workspaces/default/agent-connect",
    ] {
        assert_eq!(
            body(&app, unknown_workspace_path, StatusCode::NOT_FOUND).await,
            "workspace shell"
        );
    }
}

#[tokio::test]
async fn model_routes_use_the_dashboard_even_when_a_public_catalog_artifact_exists() {
    let fixture = Fixture::new();
    let app = fixture.router(true);
    for path in [
        "/models/?workspace=demo",
        "/models/openai/model?workspace=demo",
        "/models/",
        "/models/?workspace=",
        "/models/missing",
    ] {
        assert_eq!(
            body(&app, path, StatusCode::OK).await,
            "workspace shell",
            "{path}"
        );
    }
}

#[tokio::test]
async fn static_asset_prefixes_emit_public_cache_control() {
    let fixture = Fixture::new();
    let app = fixture.router(true);
    for (path, expected_cache) in [
        ("/assets/app.js", "public, max-age=31536000, immutable"),
        ("/_astro/style.css", "public, max-age=31536000, immutable"),
        ("/_catalog/style.css", "public, max-age=31536000, immutable"),
        ("/catalog-assets/models.js", "public, max-age=3600"),
        ("/site-assets/brand.png", "public, max-age=3600"),
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri(path)
                    .header("accept-encoding", "gzip")
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK, "{path}");
        assert_eq!(
            response.headers()["cache-control"],
            expected_cache,
            "{path}"
        );
        if path == "/assets/app.js" {
            assert_eq!(response.headers()["content-encoding"], "gzip", "{path}");
        }
    }
}

#[tokio::test]
async fn register_and_zh_routes_resolve_cleanly() {
    let fixture = Fixture::new();
    for with_site in [true, false] {
        let app = fixture.router(with_site);
        for path in ["/register", "/register/"] {
            let response = app
                .clone()
                .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(
                response.status(),
                StatusCode::OK,
                "{path} with_site={with_site}"
            );
        }
        for (path, expected_location) in [
            ("/zh", "/"),
            ("/zh/", "/"),
            ("/zh/docs", "/docs/?lang=zh-CN"),
            ("/zh/docs/", "/docs/?lang=zh-CN"),
            ("/zh/docs/agents/", "/docs/agents/?lang=zh-CN"),
            (
                "/zh/docs/agents/?tab=api",
                "/docs/agents/?tab=api&lang=zh-CN",
            ),
            ("/zh/docs/install.md", "/docs/install.md"),
        ] {
            let response = app
                .clone()
                .oneshot(Request::builder().uri(path).body(Body::empty()).unwrap())
                .await
                .unwrap();
            assert_eq!(
                response.status(),
                StatusCode::TEMPORARY_REDIRECT,
                "{path} with_site={with_site}"
            );
            assert_eq!(
                response.headers()["location"],
                expected_location,
                "{path} with_site={with_site}"
            );
        }
    }
}

#[tokio::test]
async fn zh_root_prefers_website_zh_artifact_when_present() {
    let fixture = Fixture::new();
    let zh_dir = fixture.0.join("website/zh");
    std::fs::create_dir_all(&zh_dir).unwrap();
    std::fs::write(zh_dir.join("index.html"), "chinese marketing").unwrap();

    let app = fixture.router(true);
    let response = app
        .oneshot(Request::builder().uri("/zh/").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn admin_detail_and_registrations_routes_survive_direct_reload() {
    let fixture = Fixture::new();
    for with_site in [false, true] {
        let app = fixture.router(with_site);
        for path in [
            "/admin/customers/ea0806ce-cc1d-46ec-b3f3-32d25c5ccf1e",
            "/admin/customers/personal-workspace",
            "/admin/registrations",
            "/admin/settings/registration",
            "/admin/models",
            "/admin/models/",
            "/admin/models?provider=niu-gateway",
            "/admin/authentication",
            "/admin/authentication/",
            "/admin/oauth",
            "/admin/oauth/",
        ] {
            assert_eq!(
                body(&app, path, StatusCode::OK).await,
                "workspace shell",
                "{path} with_site={with_site}"
            );
        }
    }
}
