use std::{
    collections::HashMap,
    io,
    sync::Mutex,
    time::{Duration, Instant},
};

use openidconnect::{
    AuthorizationCode, ClientId, ClientSecret, CsrfToken, EndpointMaybeSet, EndpointNotSet,
    EndpointSet, HttpRequest, HttpResponse, IssuerUrl, Nonce, PkceCodeChallenge, PkceCodeVerifier,
    RedirectUrl, Scope, TokenResponse,
    core::{CoreAuthenticationFlow, CoreClient, CoreProviderMetadata},
};
use trakkin_web::PublicUrl;
use url::Url;
use uuid::Uuid;

use super::{AuthService, invalid, random_token, username};
use crate::{
    error::ApplicationError,
    models::auth::{OWNER_ID, OidcClient, OidcSettings, secure_endpoint},
    storage::auth::Login,
};

pub(crate) const OIDC_CALLBACK: &str = "/api/v1/auth/oidc/callback";
pub(crate) const FLOW_SECONDS: i32 = 10 * 60;

pub(crate) struct Authorization {
    pub binding: String,
    pub url: String,
}

type Client = CoreClient<
    EndpointSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointMaybeSet,
    EndpointMaybeSet,
>;

enum Purpose {
    SignIn,
    Setup,
}

struct VerifiedLogin {
    pub settings: OidcSettings,
    pub purpose: Purpose,
    pub subject: String,
    pub name: String,
}

struct Flow {
    settings: OidcSettings,
    purpose: Purpose,
    client: Client,
    started: Instant,
    state: CsrfToken,
    nonce: Nonce,
    verifier: PkceCodeVerifier,
}

pub(super) struct Oidc {
    http: reqwest::Client,
    discoveries: tokio::sync::Semaphore,
    flows: Mutex<HashMap<String, Flow>>,
}

impl Flow {
    fn valid(&self) -> bool {
        self.started.elapsed().as_secs() < FLOW_SECONDS as u64
    }
}

fn failed() -> ApplicationError {
    ApplicationError::internal("OpenID Connect sign-in failed")
}

impl Oidc {
    pub(super) fn new() -> Result<Self, ApplicationError> {
        Ok(Self {
            http: reqwest::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(10))
                .build()
                .map_err(|_| {
                    ApplicationError::internal("Could not initialize the OpenID Connect client")
                })?,
            discoveries: tokio::sync::Semaphore::new(8),
            flows: Mutex::default(),
        })
    }

    async fn request(http: reqwest::Client, request: HttpRequest) -> io::Result<HttpResponse> {
        let request = reqwest::Request::try_from(request).map_err(io::Error::other)?;
        if !secure_endpoint(request.url()) {
            return Err(io::Error::other("Insecure OpenID Connect endpoint"));
        }
        let mut response = http.execute(request).await.map_err(io::Error::other)?;
        let mut result = HttpResponse::new(Vec::new());
        *result.status_mut() = response.status();
        *result.headers_mut() = std::mem::take(response.headers_mut());
        while let Some(chunk) = response.chunk().await.map_err(io::Error::other)? {
            if result.body().len() + chunk.len() > 1024 * 1024 {
                return Err(io::Error::other("OpenID Connect response too large"));
            }
            result.body_mut().extend_from_slice(&chunk);
        }
        Ok(result)
    }

    async fn begin(
        &self,
        public_url: &PublicUrl,
        settings: OidcSettings,
        purpose: Purpose,
    ) -> Result<Authorization, ApplicationError> {
        let binding = random_token()?;
        let issuer = IssuerUrl::new(settings.issuer.clone()).map_err(|_| failed())?;
        let base = public_url
            .base()
            .or(settings.fallback_origin.as_deref())
            .ok_or_else(failed)?;
        let redirect = RedirectUrl::new(format!("{base}{OIDC_CALLBACK}")).map_err(|_| failed())?;
        let _permit = self.discoveries.try_acquire().map_err(|_| failed())?;
        let metadata = CoreProviderMetadata::discover_async(issuer, &|req| {
            Self::request(self.http.clone(), req)
        })
        .await
        .map_err(|_| failed())?;
        if !secure_endpoint(metadata.authorization_endpoint().url())
            || !metadata
                .token_endpoint()
                .is_some_and(|url| secure_endpoint(url.url()))
        {
            return Err(failed());
        }
        let client = CoreClient::from_provider_metadata(
            metadata,
            ClientId::new(settings.client_id.clone()),
            settings.client_secret.clone().map(ClientSecret::new),
        )
        .set_redirect_uri(redirect);
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let (url, state, nonce) = client
            .authorize_url(
                CoreAuthenticationFlow::AuthorizationCode,
                CsrfToken::new_random,
                Nonce::new_random,
            )
            .add_scope(Scope::new("profile".into()))
            .set_pkce_challenge(challenge)
            .url();
        let mut flows = self.flows.lock().expect("OIDC flows lock");
        flows.retain(|_, flow| flow.valid());
        if flows.len() >= 128 {
            return Err(failed());
        }
        flows.insert(
            binding.clone(),
            Flow {
                purpose,
                settings,
                client,
                started: Instant::now(),
                state,
                nonce,
                verifier,
            },
        );
        Ok(Authorization {
            binding,
            url: url.into(),
        })
    }

    async fn finish(
        &self,
        binding: &str,
        state: &str,
        code: String,
    ) -> Result<VerifiedLogin, ApplicationError> {
        let flow = self
            .flows
            .lock()
            .expect("OIDC flows lock")
            .remove(binding)
            .filter(|f| f.valid() && f.state.secret() == state)
            .ok_or_else(failed)?;
        let tokens = flow
            .client
            .exchange_code(AuthorizationCode::new(code))
            .map_err(|_| failed())?
            .set_pkce_verifier(flow.verifier)
            .request_async(&|req| Self::request(self.http.clone(), req))
            .await
            .map_err(|_| failed())?;
        let id_token = tokens.id_token().ok_or_else(failed)?;
        let claims = id_token
            .claims(&flow.client.id_token_verifier(), &flow.nonce)
            .map_err(|_| failed())?;
        let subject = claims.subject().as_str();
        if subject.is_empty()
            || subject.len() > 255
            || claims
                .authorized_party()
                .is_some_and(|party| party.as_str() != flow.settings.client_id)
        {
            return Err(failed());
        }
        let name = claims
            .preferred_username()
            .map_or(subject, |value| value.as_str());
        Ok(VerifiedLogin {
            settings: flow.settings,
            purpose: flow.purpose,
            subject: subject.to_owned(),
            name: name.to_owned(),
        })
    }
}

impl AuthService {
    async fn provider(&self) -> Result<Option<OidcSettings>, ApplicationError> {
        match &self.managed {
            Some(provider) => Ok(Some(provider.clone())),
            None => self.store.oidc().await,
        }
    }

    fn client_settings(
        &self,
        origin: Option<&str>,
        client: OidcClient,
    ) -> Result<OidcSettings, ApplicationError> {
        let origin = origin
            .and_then(|value| Url::parse(value).ok())
            .filter(secure_endpoint)
            .ok_or_else(|| {
                invalid("Open Trakkin over HTTPS or on localhost to set up OpenID Connect")
            })?;
        if self
            .public_url
            .configured()
            .is_some_and(|url| origin.origin() != url.origin())
        {
            return Err(invalid(
                "Open Trakkin at its configured public URL to continue",
            ));
        }
        OidcSettings::new(
            Some(&origin),
            client.issuer.trim().to_owned(),
            client.client_id.trim().to_owned(),
            client.client_secret,
        )
        .ok_or_else(|| invalid("Enter an HTTPS issuer URL and the client ID from your provider"))
    }

    pub(crate) async fn setup_oidc(
        &self,
        code: &str,
        origin: Option<&str>,
        client: Option<OidcClient>,
    ) -> Result<Authorization, ApplicationError> {
        self.verify_setup(code).await?;
        let settings = match (&self.managed, client) {
            (Some(managed), None) => managed.clone(),
            (None, Some(client)) => self.client_settings(origin, client)?,
            _ => return Err(invalid("Sign-in settings changed. Reload to continue.")),
        };
        self.oidc
            .begin(&self.public_url, settings, Purpose::Setup)
            .await
    }

    pub(crate) async fn start_oidc(&self) -> Result<Authorization, ApplicationError> {
        if self.store.authentication_enabled().await? != Some(true) {
            return Err(invalid("Finish setting up Trakkin before signing in"));
        }
        let provider = self
            .provider()
            .await?
            .ok_or_else(|| invalid("OpenID Connect is not configured"))?;
        self.oidc
            .begin(&self.public_url, provider, Purpose::SignIn)
            .await
    }

    pub(crate) async fn finish_oidc(
        &self,
        binding: &str,
        state: &str,
        code: String,
    ) -> Result<Uuid, ApplicationError> {
        let login = self.oidc.finish(binding, state, code).await?;
        let provider = &login.settings.issuer;
        let subject = &login.subject;
        match login.purpose {
            Purpose::SignIn => self.external_user(provider, subject, &login.name).await,
            Purpose::Setup => {
                self.setup_external(
                    provider,
                    subject,
                    self.managed.is_none().then_some(&login.settings),
                )
                .await
            }
        }
    }

    pub(super) async fn setup_external(
        &self,
        provider: &str,
        subject: &str,
        settings: Option<&OidcSettings>,
    ) -> Result<Uuid, ApplicationError> {
        self.store
            .setup_owner("admin", Login::External { provider, subject }, settings)
            .await?;
        Ok(OWNER_ID)
    }

    async fn external_user(
        &self,
        provider: &str,
        subject: &str,
        display_name: &str,
    ) -> Result<Uuid, ApplicationError> {
        if let Some(id) = self.store.identity(provider, subject).await? {
            return Ok(id);
        }
        let name = username(display_name).unwrap_or("External account");
        let login = Login::External { provider, subject };
        if let Some(id) = self.store.create_user(name, login).await? {
            return Ok(id);
        }
        self.store
            .identity(provider, subject)
            .await?
            .ok_or_else(|| ApplicationError::internal("Account creation failed"))
    }
}
