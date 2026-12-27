//! JSON over HTTP, with errors that say what went wrong and hold no keys.

use std::time::Duration;

use reqwest::{Client, Method, RequestBuilder, header::HeaderMap};
use serde::de::DeserializeOwned;

use crate::config::Endpoint;

#[derive(Debug, Clone)]
pub struct Api {
    client: Client,
    base: String,
}

pub fn client(headers: HeaderMap) -> Client {
    Client::builder()
        .default_headers(headers)
        .timeout(Duration::from_secs(20))
        .connect_timeout(Duration::from_secs(5))
        .build()
        .expect("the HTTP client's settings are fixed")
}

impl Api {
    /// `header` carries the key: its name, and what comes before the key.
    pub fn new(endpoint: &Endpoint, header: &'static str, prefix: &str, suffix: &str) -> Self {
        let mut headers = HeaderMap::new();
        if let Ok(mut value) = format!("{prefix}{}{suffix}", endpoint.key).parse::<reqwest::header::HeaderValue>() {
            value.set_sensitive(true);
            headers.insert(header, value);
        }
        Self {
            client: client(headers),
            base: endpoint.url.clone(),
        }
    }

    pub fn request(&self, path: &str) -> RequestBuilder {
        self.client.get(format!("{}{path}", self.base))
    }

    /// Changes something: with JSON, if there's any to send.
    pub async fn send(&self, method: Method, path: &str, body: Option<&serde_json::Value>) -> Result<(), String> {
        let mut request = self.client.request(method, format!("{}{path}", self.base));
        if let Some(body) = body {
            request = request.json(body);
        }
        let response = request.send().await.map_err(explain)?;
        response.error_for_status().map(drop).map_err(explain)
    }

    /// Changes something, and says what became of it.
    pub async fn post<T: DeserializeOwned>(&self, path: &str, body: &serde_json::Value) -> Result<T, String> {
        let request = self.client.post(format!("{}{path}", self.base)).json(body);
        let response = request.send().await.map_err(explain)?;
        let response = response.error_for_status().map_err(explain)?;
        response.json().await.map_err(explain)
    }

    /// qBittorrent takes forms.
    pub async fn form(&self, path: &str, fields: &[(&str, &str)]) -> Result<(), String> {
        let request = self.client.post(format!("{}{path}", self.base)).form(fields);
        let response = request.send().await.map_err(explain)?;
        response.error_for_status().map(drop).map_err(explain)
    }

    pub async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, String> {
        let response = self.request(path).send().await.map_err(explain)?;
        response
            .error_for_status()
            .map_err(explain)?
            .json()
            .await
            .map_err(explain)
    }
}

/// For the page: no address, which reqwest's own message has.
pub fn explain(error: reqwest::Error) -> String {
    if let Some(status) = error.status() {
        return match status.as_u16() {
            401 | 403 => "refused the API key".to_owned(),
            code => format!("answered with an error ({code})"),
        };
    }
    if error.is_timeout() {
        "didn't answer in time".to_owned()
    } else if error.is_connect() {
        "can't be reached".to_owned()
    } else if error.is_decode() {
        "answered with something unexpected".to_owned()
    } else {
        "stopped answering".to_owned()
    }
}
