use super::*;
use axum::http::Method;
use niu_storage::{OperatorAuditActor, OperatorRole, OperatorScope};

const BOOTSTRAP: &str = "niu-test-admin-token-that-is-long-1234";

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn session_roles_are_explicit_and_provider_memberships_do_not_grant_portal_access(
    pool: sqlx::PgPool,
) {
    let state = test_state(None, pool.clone());
    let scope = state.store.default_workspace().await.unwrap();
    let issued = state
        .store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: Some(scope.project_id),
            },
            "Role switch member",
            OperatorRole::Owner,
            28800,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    sqlx::query("UPDATE admin_sessions SET browser_session=true WHERE id=$1")
        .bind(issued.session.id)
        .execute(&pool)
        .await
        .unwrap();
    let provider = state
        .store
        .create_provider_business("Administration-only Provider")
        .await
        .unwrap();
    state
        .store
        .set_provider_member_audited(
            provider,
            issued.operator_id,
            "manager",
            true,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let app = router(state);
    let (_, identity) = call(&app, Method::GET, "/api/v1/session", &issued.token, None).await;
    assert_eq!(
        identity["data"]["roles"],
        json!({"available":["user"],"active":"user","switchable":false})
    );
    assert_eq!(identity["data"]["provider_memberships"], json!([]));
    for path in [
        "/api/v1/admin/providers/memberships".to_owned(),
        format!("/api/v1/admin/providers/{provider}/dashboard"),
        format!("/api/v1/admin/providers/{provider}/offers"),
        format!("/api/v1/admin/providers/{provider}/settlements"),
    ] {
        assert_eq!(
            call(&app, Method::GET, &path, &issued.token, None).await.0,
            StatusCode::FORBIDDEN,
            "{path}"
        );
    }
    assert_eq!(
        call(
            &app,
            Method::PUT,
            "/api/v1/session/role",
            &issued.token,
            Some(json!({"role":"admin"}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            &app,
            Method::PUT,
            "/api/v1/session/role",
            &issued.token,
            Some(json!({"role":"provider"}))
        )
        .await
        .0,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let grant = format!("/api/v1/admin/members/{}/role", issued.operator_id);
    assert_eq!(
        call(
            &app,
            Method::PUT,
            &grant,
            BOOTSTRAP,
            Some(json!({"enabled":true,"expected_enabled":false}))
        )
        .await
        .0,
        StatusCode::OK
    );
    let (_, identity) = call(&app, Method::GET, "/api/v1/session", &issued.token, None).await;
    assert_eq!(
        identity["data"]["roles"],
        json!({"available":["user","admin"],"active":"user","switchable":true})
    );
    let (status, identity) = call(
        &app,
        Method::PUT,
        "/api/v1/session/role",
        &issued.token,
        Some(json!({"role":"admin"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(identity["data"]["roles"]["active"], "admin");
    assert_eq!(
        identity["data"]["operator"]["project_id"],
        scope.project_id.to_string()
    );
    assert_eq!(
        call(
            &app,
            Method::GET,
            &format!("/api/v1/admin/providers/{provider}/dashboard"),
            &issued.token,
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    let (status, identity) = call(
        &app,
        Method::PUT,
        "/api/v1/session/role",
        &issued.token,
        Some(json!({"role":"user"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(identity["data"]["roles"]["active"], "user");
    assert_eq!(
        call(
            &app,
            Method::GET,
            &format!("/api/v1/admin/providers/{provider}/dashboard"),
            &issued.token,
            None
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    // Explicit installation credentials have one non-switchable administrative role.
    let (_, identity) = call(&app, Method::GET, "/api/v1/session", BOOTSTRAP, None).await;
    assert_eq!(
        identity["data"]["roles"],
        json!({"available":["admin"],"active":"admin","switchable":false})
    );
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn browser_admin_mode_defaults_to_user_and_rechecks_authority(pool: sqlx::PgPool) {
    let state = test_state(None, pool.clone());
    let scope = state.store.default_workspace().await.unwrap();
    let issued = state
        .store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: Some(scope.project_id),
            },
            "Mode administrator",
            OperatorRole::Owner,
            28800,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    sqlx::query("UPDATE admin_sessions SET browser_session=true WHERE id=$1")
        .bind(issued.session.id)
        .execute(&pool)
        .await
        .unwrap();
    let app = router(state);
    // An ungranted user cannot enable administrator mode.
    assert_eq!(
        call(
            &app,
            Method::PUT,
            "/api/v1/session/role",
            &issued.token,
            Some(json!({"role":"admin"}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let grant_path = format!("/api/v1/admin/members/{}/role", issued.operator_id);
    assert_eq!(
        call(
            &app,
            Method::PUT,
            &grant_path,
            &issued.token,
            Some(json!({"enabled":true,"expected_enabled":false}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            &app,
            Method::PUT,
            &grant_path,
            BOOTSTRAP,
            Some(json!({"enabled":true,"expected_enabled":false}))
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        call(
            &app,
            Method::PUT,
            &grant_path,
            BOOTSTRAP,
            Some(json!({"enabled":true,"expected_enabled":false}))
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
    let (_, grant) = call(&app, Method::GET, &grant_path, BOOTSTRAP, None).await;
    assert_eq!(grant["data"]["enabled"], true);
    let (_, user) = call(&app, Method::GET, "/api/v1/session", &issued.token, None).await;
    assert_eq!(
        user["data"]["admin_mode"],
        json!({"available":true,"enabled":false})
    );
    assert_eq!(
        call(
            &app,
            Method::GET,
            "/api/v1/admin/providers/connections",
            &issued.token,
            None
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    for _ in 0..2 {
        let (status, admin) = call(
            &app,
            Method::PUT,
            "/api/v1/session/role",
            &issued.token,
            Some(json!({"role":"admin"})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(admin["data"]["permissions"]["platform_admin"], true);
        assert_eq!(
            call(
                &app,
                Method::GET,
                "/api/v1/admin/providers/connections",
                &issued.token,
                None
            )
            .await
            .0,
            StatusCode::OK
        );
        // Reloading identity retains server-side mode and tenant scope.
        let (_, identity) = call(&app, Method::GET, "/api/v1/session", &issued.token, None).await;
        assert_eq!(identity["data"]["admin_mode"]["enabled"], true);
        assert_eq!(
            identity["data"]["operator"]["project_id"],
            scope.project_id.to_string()
        );
        let (status, user) = call(
            &app,
            Method::PUT,
            "/api/v1/session/role",
            &issued.token,
            Some(json!({"role":"user"})),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(user["data"]["permissions"]["platform_admin"], false);
        assert_eq!(
            call(
                &app,
                Method::GET,
                "/api/v1/admin/providers/connections",
                &issued.token,
                None
            )
            .await
            .0,
            StatusCode::FORBIDDEN
        );
    }
    call(
        &app,
        Method::PUT,
        "/api/v1/session/role",
        &issued.token,
        Some(json!({"role":"admin"})),
    )
    .await;
    sqlx::query("UPDATE admin_sessions SET admin_mode_until=clock_timestamp()-interval '1 second' WHERE id=$1")
        .bind(issued.session.id).execute(&pool).await.unwrap();
    assert_eq!(
        call(
            &app,
            Method::GET,
            "/api/v1/admin/providers/connections",
            &issued.token,
            None
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            &app,
            Method::PUT,
            "/api/v1/session/role",
            &issued.token,
            Some(json!({"role":"admin"}))
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        call(
            &app,
            Method::PUT,
            &grant_path,
            BOOTSTRAP,
            Some(json!({"enabled":false,"expected_enabled":true}))
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        call(
            &app,
            Method::GET,
            "/api/v1/admin/providers/connections",
            &issued.token,
            None
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        call(
            &app,
            Method::PUT,
            "/api/v1/session/role",
            &issued.token,
            Some(json!({"role":"admin"}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM admin_mode_events WHERE session_id=$1")
            .bind(issued.session.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count, 6);
    let grants: i64 = sqlx::query_scalar("SELECT count(*) FROM platform_admin_events WHERE operator_id=$1 AND actor_kind='installation'").bind(issued.operator_id).fetch_one(&pool).await.unwrap();
    assert_eq!(grants, 2);
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn scoped_directory_filters_before_list_limits(pool: sqlx::PgPool) {
    let state = test_state(None, pool.clone());
    let scope = state.store.default_workspace().await.unwrap();
    sqlx::query("INSERT INTO organizations (id,name,created_at) SELECT gen_random_uuid(),'earlier organization',now()-interval '1 day' FROM generate_series(1,1001)")
        .execute(&pool).await.unwrap();
    sqlx::query("INSERT INTO projects (id,organization_id,name,created_at) SELECT gen_random_uuid(),$1,'earlier project',now()-interval '1 day' FROM generate_series(1,1001)")
        .bind(scope.organization_id).execute(&pool).await.unwrap();
    let operator = state
        .store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: Some(scope.project_id),
            },
            "late project viewer",
            OperatorRole::Viewer,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let app = router(state);
    let (status, organizations) = call(
        &app,
        Method::GET,
        "/api/v1/organizations",
        &operator.token,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(organizations["data"].as_array().unwrap().len(), 1);
    assert_eq!(
        organizations["data"][0]["id"],
        scope.organization_id.to_string()
    );
    let (status, projects) = call(
        &app,
        Method::GET,
        &format!(
            "/api/v1/workspaces?organization_id={}",
            scope.organization_id
        ),
        &operator.token,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(projects["data"].as_array().unwrap().len(), 1);
    assert_eq!(projects["data"][0]["id"], scope.project_id.to_string());
}

async fn call(
    app: &Router,
    method: Method,
    path: &str,
    token: &str,
    payload: Option<Value>,
) -> (StatusCode, Value) {
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .header("authorization", format!("Bearer {token}"))
                .header("content-type", "application/json")
                .body(axum::body::Body::from(
                    payload.map(|value| value.to_string()).unwrap_or_default(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.headers()["cache-control"], "no-store");
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        if body.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&body)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&body).into_owned()))
        },
    )
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn platform_admin_session_rechecks_grants_without_expanding_customer_scope(
    pool: sqlx::PgPool,
) {
    let state = test_state(None, pool.clone());
    let scope = state.store.default_workspace().await.unwrap();
    let issued = state
        .store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: Some(scope.project_id),
            },
            "Platform administrator",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let app = router(state);
    assert_eq!(
        call(
            &app,
            Method::GET,
            "/api/v1/admin/providers/connections",
            &issued.token,
            None
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    sqlx::query("UPDATE admin_operators SET platform_admin=true WHERE id=$1")
        .bind(issued.operator_id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        call(
            &app,
            Method::GET,
            "/api/v1/admin/providers/connections",
            &issued.token,
            None
        )
        .await
        .0,
        StatusCode::OK
    );
    let (_, identity) = call(&app, Method::GET, "/api/v1/session", &issued.token, None).await;
    assert_eq!(identity["data"]["kind"], "operator");
    assert_eq!(identity["data"]["permissions"]["platform_admin"], true);
    assert_eq!(
        identity["data"]["operator"]["project_id"],
        scope.project_id.to_string()
    );
    let (_, organizations) = call(
        &app,
        Method::GET,
        "/api/v1/organizations",
        &issued.token,
        None,
    )
    .await;
    assert_eq!(organizations["data"].as_array().unwrap().len(), 1);
    assert_eq!(
        organizations["data"][0]["id"],
        scope.organization_id.to_string()
    );
    let foreign = format!("/api/v1/workspaces?organization_id={}", Uuid::new_v4());
    assert_eq!(
        call(&app, Method::GET, &foreign, &issued.token, None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
    sqlx::query("UPDATE admin_operators SET platform_admin=false WHERE id=$1")
        .bind(issued.operator_id)
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        call(
            &app,
            Method::GET,
            "/api/v1/admin/providers/connections",
            &issued.token,
            None
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    let (_, identity) = call(&app, Method::GET, "/api/v1/session", &issued.token, None).await;
    assert_eq!(identity["data"]["permissions"]["platform_admin"], false);
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn session_identity_rechecks_role_scope_expiry_and_revocation(pool: sqlx::PgPool) {
    let state = test_state(None, pool.clone());
    let store = state.store.clone();
    let scope = store.default_workspace().await.unwrap();
    let app = router(state);
    let (status, identity) = call(&app, Method::GET, "/api/v1/session", BOOTSTRAP, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(identity["data"]["kind"], "installation");
    assert!(identity["data"]["operator"].is_null());
    assert_eq!(
        identity["data"]["permissions"],
        json!({"read":true,"write":true,"manage_operators":true,"platform_admin":true,"root_admin":true})
    );

    for (role, write, manage) in [
        (OperatorRole::Owner, true, true),
        (OperatorRole::Admin, true, false),
        (OperatorRole::Viewer, false, false),
    ] {
        let issued = store
            .create_operator(
                OperatorScope {
                    organization_id: scope.organization_id,
                    project_id: Some(scope.project_id),
                },
                "scoped operator",
                role,
                3600,
                OperatorAuditActor::Installation,
            )
            .await
            .unwrap();
        let (status, identity) =
            call(&app, Method::GET, "/api/v1/session", &issued.token, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(identity["data"]["kind"], "operator");
        assert_eq!(
            identity["data"]["operator"]["id"],
            issued.operator_id.to_string()
        );
        assert_eq!(
            identity["data"]["operator"]["organization_id"],
            scope.organization_id.to_string()
        );
        assert_eq!(
            identity["data"]["operator"]["project_id"],
            scope.project_id.to_string()
        );
        assert_eq!(
            identity["data"]["operator"]["role"],
            serde_json::to_value(role).unwrap()
        );
        assert_eq!(
            identity["data"]["permissions"],
            json!({"read":true,"write":write,"manage_operators":manage,"platform_admin":false,"root_admin":false})
        );
        assert!(!identity.to_string().contains(&issued.token));
        store
            .revoke_operator_session(
                issued.operator_id,
                issued.session.id,
                OperatorAuditActor::Installation,
            )
            .await
            .unwrap();
        assert_eq!(
            call(&app, Method::GET, "/api/v1/session", &issued.token, None)
                .await
                .0,
            StatusCode::UNAUTHORIZED
        );
        let expired = store
            .create_operator_session(issued.operator_id, 60, OperatorAuditActor::Installation)
            .await
            .unwrap();
        sqlx::query("UPDATE admin_sessions SET expires_at_unix=1 WHERE id=$1")
            .bind(expired.session.id)
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(
            call(&app, Method::GET, "/api/v1/session", &expired.token, None)
                .await
                .0,
            StatusCode::UNAUTHORIZED
        );
    }
    let org_owner = store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: None,
            },
            "organization owner",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let (_, identity) = call(&app, Method::GET, "/api/v1/session", &org_owner.token, None).await;
    assert!(identity["data"]["operator"]["project_id"].is_null());
    let client = store
        .issue_key(scope, "inference only", &["fast".into()], 60)
        .await
        .unwrap();
    for token in [&client.token, "invalid", ""] {
        assert_eq!(
            call(&app, Method::GET, "/api/v1/session", token, None)
                .await
                .0,
            StatusCode::UNAUTHORIZED
        );
    }
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn operator_http_workflow_enforces_scope_and_revokes_sessions(pool: sqlx::PgPool) {
    let state = test_state(None, pool);
    let store = state.store.clone();
    let scope = store.default_workspace().await.unwrap();
    let sibling = store
        .create_project(scope.organization_id, "sibling")
        .await
        .unwrap();
    let foreign_org = store.create_organization("foreign").await.unwrap();
    let foreign_scope = store.create_project(foreign_org, "foreign").await.unwrap();
    let owner = store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: Some(scope.project_id),
            },
            "owner",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let foreign = store
        .create_operator(
            OperatorScope {
                organization_id: foreign_org,
                project_id: Some(foreign_scope.project_id),
            },
            "foreign owner",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let app = router(state);
    let create = |organization_id: Uuid, project_id: Option<Uuid>, role: &str| {
        json!({
            "organization_id":organization_id, "project_id":project_id,
            "name":"team member", "role":role, "expires_in_seconds":3600,
        })
    };
    for (org, project) in [
        (scope.organization_id, None),
        (scope.organization_id, Some(sibling.project_id)),
        (foreign_org, Some(foreign_scope.project_id)),
    ] {
        assert_eq!(
            call(
                &app,
                Method::POST,
                "/api/v1/members",
                &owner.token,
                Some(create(org, project, "owner"))
            )
            .await
            .0,
            StatusCode::NOT_FOUND
        );
    }
    let (status, created) = call(
        &app,
        Method::POST,
        "/api/v1/members",
        &owner.token,
        Some(create(
            scope.organization_id,
            Some(scope.project_id),
            "viewer",
        )),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let id = created["operator"]["id"].as_str().unwrap();
    let viewer_token = created["token"].as_str().unwrap();
    let base = format!("/api/v1/members/{id}");
    let sessions = format!("{base}/sessions");
    assert_eq!(
        call(&app, Method::GET, "/api/v1/members", viewer_token, None)
            .await
            .0,
        StatusCode::FORBIDDEN
    );
    let (status, listed) = call(&app, Method::GET, "/api/v1/members", &owner.token, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listed["data"].as_array().unwrap().len(), 2);
    assert!(
        !listed
            .to_string()
            .contains(&foreign.operator_id.to_string())
    );
    assert!(!listed.to_string().contains(viewer_token));
    for role in [OperatorRole::Admin, OperatorRole::Viewer] {
        let limited = store
            .create_operator(
                OperatorScope {
                    organization_id: scope.organization_id,
                    project_id: Some(scope.project_id),
                },
                "limited role",
                role,
                3600,
                OperatorAuditActor::Installation,
            )
            .await
            .unwrap();
        for (method, path, payload) in [
            (Method::GET, "/api/v1/members".to_owned(), None),
            (
                Method::POST,
                "/api/v1/members".to_owned(),
                Some(create(
                    scope.organization_id,
                    Some(scope.project_id),
                    "owner",
                )),
            ),
            (Method::GET, sessions.clone(), None),
            (
                Method::POST,
                sessions.clone(),
                Some(json!({"expires_in_seconds":600})),
            ),
            (Method::DELETE, base.clone(), None),
        ] {
            assert_eq!(
                call(&app, method, &path, &limited.token, payload).await.0,
                StatusCode::FORBIDDEN
            );
        }
    }
    assert_eq!(
        call(
            &app,
            Method::GET,
            &format!("/api/v1/members/{}/sessions", foreign.operator_id),
            &owner.token,
            None
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(
            &app,
            Method::DELETE,
            &format!("/api/v1/members/{}", foreign.operator_id),
            &owner.token,
            None
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let (status, issued) = call(
        &app,
        Method::POST,
        &sessions,
        &owner.token,
        Some(json!({"expires_in_seconds":600})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let second_token = issued["token"].as_str().unwrap();
    let (_, listed) = call(&app, Method::GET, &sessions, &owner.token, None).await;
    assert_eq!(listed["data"].as_array().unwrap().len(), 2);
    assert!(!listed.to_string().contains(second_token));
    let revoke = format!("{sessions}/{}", issued["session"]["id"].as_str().unwrap());
    assert_eq!(
        call(&app, Method::DELETE, &revoke, &owner.token, None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(&app, Method::GET, "/api/v1/session", second_token, None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(&app, Method::GET, "/api/v1/session", viewer_token, None)
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        call(&app, Method::DELETE, &base, &owner.token, None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        call(&app, Method::GET, "/api/v1/session", viewer_token, None)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(
            &app,
            Method::POST,
            &sessions,
            &owner.token,
            Some(json!({"expires_in_seconds":600}))
        )
        .await
        .0,
        StatusCode::CONFLICT
    );
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn workspace_key_last_use_is_reader_safe_and_not_inference_accessible(pool: sqlx::PgPool) {
    let state = test_state(None, pool.clone());
    let store = state.store.clone();
    let scope = store.default_workspace().await.unwrap();
    let other = store
        .create_project(scope.organization_id, "Private key activity")
        .await
        .unwrap();
    let key = store
        .issue_key(scope, "Observed workspace key", &["fast".into()], 3600)
        .await
        .unwrap();
    let unused = store
        .issue_key(scope, "No recorded dispatch", &["fast".into()], 3600)
        .await
        .unwrap();
    let principal = store.authenticate(&key.token).await.unwrap();
    let operation = store.create_operation(scope, "fast").await.unwrap();
    let attempt = store
        .prepare_attempt(scope, operation, "fast", "fixture")
        .await
        .unwrap();
    store.mark_dispatched(&principal, attempt).await.unwrap();
    let expected = store
        .list_keys(scope)
        .await
        .unwrap()
        .into_iter()
        .find(|item| item.id == key.id)
        .unwrap()
        .last_used_at_ms
        .unwrap();
    let reader = store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: Some(scope.project_id),
            },
            "Workspace activity reader",
            OperatorRole::Viewer,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let app = router(state);
    let path = format!("/api/v1/workspaces/{}/keys", scope.project_id);
    let (status, body) = call(&app, Method::GET, &path, &reader.token, None).await;
    assert_eq!(status, StatusCode::OK);
    let keys = body["data"].as_array().unwrap();
    assert_eq!(keys.len(), 2);
    let observed = keys
        .iter()
        .find(|item| item["id"] == key.id.to_string())
        .unwrap();
    assert_eq!(observed["last_used_at_ms"], expected);
    assert_eq!(observed["name"], "Observed workspace key");
    assert!(
        keys.iter()
            .find(|item| item["id"] == unused.id.to_string())
            .unwrap()["last_used_at_ms"]
            .is_null()
    );
    for item in keys {
        let actual = item
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect::<std::collections::BTreeSet<_>>();
        let expected = [
            "id",
            "revision",
            "name",
            "allowed_models",
            "expires_at_ms",
            "last_used_at_ms",
            "revoked",
            "expired",
        ]
        .into_iter()
        .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(actual, expected);
        assert_eq!(item["revision"], 1);
        assert!(item.get("token").is_none());
        assert!(item.get("token_hash").is_none());
        assert!(item.get("supplier_cost").is_none());
    }
    assert!(!body.to_string().contains(&key.token));
    assert!(!body.to_string().contains(&reader.token));
    assert_eq!(
        call(&app, Method::GET, &path, &key.token, None).await.0,
        StatusCode::UNAUTHORIZED
    );
    let foreign = format!("/api/v1/workspaces/{}/keys", other.project_id);
    assert_eq!(
        call(&app, Method::GET, &foreign, &reader.token, None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrations = "../../crates/storage/migrations")]
#[ignore = "requires PostgreSQL"]
async fn root_admin_delegation_admin_first_login_and_last_root_protection(pool: sqlx::PgPool) {
    let mut state = test_state(None, pool.clone());
    state.password_auth = Some(Arc::new(
        crate::admin::passwords::Runtime::new("https://niu.example.test")
            .await
            .unwrap(),
    ));
    let store = state.store.clone();
    let app = router(state.clone());

    let browser_call = |method: Method,
                        path: String,
                        cookie: Option<String>,
                        bearer: Option<String>,
                        body: Option<Value>| {
        let app = app.clone();
        async move {
            let mut req = Request::builder()
                .method(method)
                .uri(&path)
                .header("origin", "https://niu.example.test")
                .header("sec-fetch-site", "same-origin");
            if let Some(cookie) = cookie {
                req = req.header("cookie", cookie);
            }
            if let Some(bearer) = bearer {
                req = req.header("authorization", format!("Bearer {bearer}"));
            }
            let body = match body {
                Some(v) => {
                    req = req.header("content-type", "application/json");
                    axum::body::Body::from(v.to_string())
                }
                None => axum::body::Body::empty(),
            };
            let res = app.oneshot(req.body(body).unwrap()).await.unwrap();
            let status = res.status();
            let headers = res.headers().clone();
            let bytes = axum::body::to_bytes(res.into_body(), 1024 * 1024)
                .await
                .unwrap();
            let json = if bytes.is_empty() {
                Value::Null
            } else {
                serde_json::from_slice(&bytes).unwrap()
            };
            (status, headers, json)
        }
    };

    let extract_cookie = |headers: &HeaderMap| -> String {
        headers
            .get_all("set-cookie")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find_map(|s| s.split(';').next().map(str::to_owned))
            .expect("browser session cookie")
    };

    // 1. Initial /setup creates the first Root Administrator.
    let (status, _setup_headers, setup_body) = browser_call(
        Method::POST,
        "/api/v1/setup".to_string(),
        None,
        Some(BOOTSTRAP.to_string()),
        Some(json!({
            "name": "Alice Root",
            "email": "root@example.test",
            "password": "RootPassword123!"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{setup_body}");
    let root_operator_id: Uuid = setup_body["data"]["session"]["operator_id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();

    // 2. Fresh browser login for Root Admin starts with active admin mode + root_admin permission.
    let (status, root_login_headers, _) = browser_call(
        Method::POST,
        "/api/v1/auth/browser/login".to_string(),
        None,
        None,
        Some(json!({
            "email": "root@example.test",
            "password": "RootPassword123!"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let root_cookie = extract_cookie(&root_login_headers);

    let (status, _, root_session) = browser_call(
        Method::GET,
        "/api/v1/session".to_string(),
        Some(root_cookie.clone()),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(root_session["data"]["permissions"]["platform_admin"], true);
    assert_eq!(root_session["data"]["permissions"]["root_admin"], true);
    assert_eq!(root_session["data"]["admin_mode"]["enabled"], true);

    // Create a second regular user with password login (ops@example.test).
    let scope = store.default_workspace().await.unwrap();
    let ops = store
        .create_operator(
            OperatorScope {
                organization_id: scope.organization_id,
                project_id: None,
            },
            "Bob Ops",
            OperatorRole::Owner,
            3600,
            OperatorAuditActor::Installation,
        )
        .await
        .unwrap();
    let (status, _, _) = browser_call(
        Method::PUT,
        format!("/api/v1/members/{}/password", ops.operator_id),
        None,
        Some(BOOTSTRAP.to_string()),
        Some(json!({
            "email": "ops@example.test",
            "password": "OpsPassword1234!"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    // 3. Root admin must supply correct current_password to grant platform_admin.
    let (status, _, err_body) = browser_call(
        Method::POST,
        "/api/v1/admin/administrators".to_string(),
        Some(root_cookie.clone()),
        None,
        Some(json!({
            "email": "ops@example.test",
            "level": "platform_admin",
            "current_password": "WrongPassword!"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(err_body["error"]["type"], "password_confirmation_failed");

    let (status, _, granted) = browser_call(
        Method::POST,
        "/api/v1/admin/administrators".to_string(),
        Some(root_cookie.clone()),
        None,
        Some(json!({
            "email": "ops@example.test",
            "level": "platform_admin",
            "reason": "Daily provider operations",
            "current_password": "RootPassword123!"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{granted}");
    assert_eq!(granted["data"]["administrator"]["level"], "platform_admin");
    assert_eq!(granted["data"]["administrator"]["root_admin"], false);
    assert_eq!(granted["data"]["administrator"]["granted_by"], "Alice Root");

    // Audit log projects real root admin actor label.
    let (status, _, audit) = browser_call(
        Method::GET,
        "/api/v1/admin/audit?category=access".to_string(),
        Some(root_cookie.clone()),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let events = audit["data"].as_array().unwrap();
    let grant_event = events
        .iter()
        .find(|e| e["action"] == "platform_access_granted" && e["target_label"] == "Bob Ops")
        .expect("platform_access_granted audit event");
    assert_eq!(grant_event["actor_kind"], "root_admin");
    assert_eq!(grant_event["actor_label"], "Alice Root");

    // 4. Delegated platform admin signs in: starts in user mode, can activate admin mode,
    //    can read administrators list, but gets 403 on mutations.
    let (status, ops_login_headers, _) = browser_call(
        Method::POST,
        "/api/v1/auth/browser/login".to_string(),
        None,
        None,
        Some(json!({
            "email": "ops@example.test",
            "password": "OpsPassword1234!"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let ops_cookie = extract_cookie(&ops_login_headers);

    let (status, _, ops_session) = browser_call(
        Method::GET,
        "/api/v1/session".to_string(),
        Some(ops_cookie.clone()),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ops_session["data"]["permissions"]["platform_admin"], false);
    assert_eq!(ops_session["data"]["permissions"]["root_admin"], false);
    assert_eq!(ops_session["data"]["admin_mode"]["available"], true);

    let (status, _, ops_elevated) = browser_call(
        Method::PUT,
        "/api/v1/session/role".to_string(),
        Some(ops_cookie.clone()),
        None,
        Some(json!({ "role": "admin" })),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ops_elevated["data"]["permissions"]["platform_admin"], true);
    assert_eq!(ops_elevated["data"]["permissions"]["root_admin"], false);

    let (status, _, list_for_ops) = browser_call(
        Method::GET,
        "/api/v1/admin/administrators".to_string(),
        Some(ops_cookie.clone()),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list_for_ops["data"]["can_manage"], false);
    assert_eq!(list_for_ops["data"]["root_admin_count"], 1);
    assert_eq!(
        list_for_ops["data"]["administrators"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    let (status, _, _) = browser_call(
        Method::POST,
        "/api/v1/admin/administrators".to_string(),
        Some(ops_cookie.clone()),
        None,
        Some(json!({
            "email": "root@example.test",
            "level": "platform_admin",
            "current_password": "OpsPassword1234!"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (status, _, _) = browser_call(
        Method::DELETE,
        format!("/api/v1/admin/administrators/{root_operator_id}"),
        Some(ops_cookie.clone()),
        None,
        Some(json!({ "current_password": "OpsPassword1234!" })),
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // 5. Last remaining root administrator cannot be demoted or revoked.
    let (status, _, err_demote) = browser_call(
        Method::PUT,
        format!("/api/v1/admin/administrators/{root_operator_id}"),
        Some(root_cookie.clone()),
        None,
        Some(json!({
            "level": "platform_admin",
            "current_password": "RootPassword123!"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(err_demote["error"]["type"], "last_root_administrator");

    let (status, _, err_revoke) = browser_call(
        Method::DELETE,
        format!("/api/v1/admin/administrators/{root_operator_id}"),
        Some(root_cookie.clone()),
        None,
        Some(json!({ "current_password": "RootPassword123!" })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(err_revoke["error"]["type"], "last_root_administrator");

    let (status, _, _) = browser_call(
        Method::PUT,
        format!("/api/v1/admin/members/{root_operator_id}/role"),
        None,
        Some(BOOTSTRAP.to_string()),
        Some(json!({ "enabled": false, "expected_enabled": true })),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);

    // 6. Promote Bob Ops to root_admin -> now Bob can revoke Alice Root, immediately clearing Alice's admin mode.
    let (status, _, promoted) = browser_call(
        Method::PUT,
        format!("/api/v1/admin/administrators/{}", ops.operator_id),
        Some(root_cookie.clone()),
        None,
        Some(json!({
            "level": "root_admin",
            "reason": "Secondary root custodian",
            "current_password": "RootPassword123!"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{promoted}");
    assert_eq!(promoted["data"]["administrator"]["root_admin"], true);

    let (status, _, revoked) = browser_call(
        Method::DELETE,
        format!("/api/v1/admin/administrators/{root_operator_id}"),
        Some(ops_cookie.clone()),
        None,
        Some(json!({
            "reason": "Role handoff complete",
            "current_password": "OpsPassword1234!"
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{revoked}");

    // Alice's previously active root browser session immediately loses admin access.
    let (status, _, _) = browser_call(
        Method::GET,
        "/api/v1/admin/administrators".to_string(),
        Some(root_cookie.clone()),
        None,
        None,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}
