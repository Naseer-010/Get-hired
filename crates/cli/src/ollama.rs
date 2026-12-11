//! Native Ollama setup. No shell interpolation or coding-agent process is involved.
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::{process::Stdio, time::Duration};

pub fn native_endpoint(endpoint: &str) -> Result<String> {
    let mut url =
        reqwest::Url::parse(endpoint).context("Ollama endpoint must be an HTTP(S) URL")?;
    anyhow::ensure!(
        matches!(url.scheme(), "http" | "https"),
        "Ollama endpoint must use HTTP or HTTPS"
    );
    anyhow::ensure!(
        url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "Use an Ollama endpoint without embedded credentials, query or fragment"
    );
    let path = url
        .path()
        .trim_end_matches('/')
        .trim_end_matches("/v1")
        .to_string();
    url.set_path(&path);
    Ok(url.as_str().trim_end_matches('/').to_string())
}

fn local_endpoint(endpoint: &str) -> bool {
    reqwest::Url::parse(endpoint)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .is_some_and(|host| matches!(host.as_str(), "localhost" | "127.0.0.1" | "[::1]" | "::1"))
}

pub async fn list_models(endpoint: &str) -> Result<Vec<String>> {
    let endpoint = native_endpoint(endpoint)?;
    let data: Value = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()?
        .get(format!("{endpoint}/api/tags"))
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?;
    let models = data["models"]
        .as_array()
        .context("Ollama returned no models array")?;
    Ok(models
        .iter()
        .filter_map(|m| m["name"].as_str().or(m["model"].as_str()))
        .map(str::to_string)
        .collect())
}

/// Start the installed local daemon when needed; remote endpoints must already be available.
pub async fn ensure_running(endpoint: &str) -> Result<Vec<String>> {
    let endpoint = native_endpoint(endpoint)?;
    if let Ok(models) = list_models(&endpoint).await {
        return Ok(models);
    }
    anyhow::ensure!(
        local_endpoint(&endpoint),
        "Ollama server is unavailable at {endpoint}. Start that server and retry setup."
    );
    let mut command = tokio::process::Command::new("ollama");
    command
        .arg("serve")
        .env("OLLAMA_HOST", &endpoint)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child=command.spawn().context("Ollama is not running and its CLI could not start. Install Ollama from https://ollama.com/download, open it, then run get-hired setup models again")?;
    println!("Starting the local Ollama server...");
    for _ in 0..20 {
        tokio::time::sleep(Duration::from_millis(500)).await;
        if let Ok(models) = list_models(&endpoint).await {
            return Ok(models);
        }
        if child.try_wait()?.is_some() {
            break;
        }
    }
    anyhow::bail!("Ollama did not become ready at {endpoint}. Open Ollama or run `ollama serve`, check the endpoint, then retry setup models.")
}

fn same_model(available: &str, requested: &str) -> bool {
    available == requested
        || (!requested.contains(':') && available == format!("{requested}:latest"))
}

/// Read JSON status lines even when HTTP chunk boundaries split a line.
async fn status_stream(mut response: reqwest::Response) -> Result<()> {
    response = response.error_for_status()?;
    let mut buffer = Vec::new();
    let mut last = String::new();
    let mut complete = false;
    while let Some(chunk) = response.chunk().await? {
        buffer.extend_from_slice(&chunk);
        anyhow::ensure!(
            buffer.len() <= 1024 * 1024,
            "Ollama status response exceeds 1 MiB without a newline"
        );
        while let Some(end) = buffer.iter().position(|b| *b == b'\n') {
            let line: Vec<_> = buffer.drain(..=end).collect();
            if line.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            let value: Value =
                serde_json::from_slice(&line).context("Invalid Ollama progress response")?;
            progress(&value, &mut last, &mut complete)?;
        }
    }
    if !buffer.iter().all(u8::is_ascii_whitespace) {
        progress(
            &serde_json::from_slice::<Value>(&buffer)?,
            &mut last,
            &mut complete,
        )?;
    }
    anyhow::ensure!(
        complete,
        "Ollama operation ended without a success status; retry setup to resume the download"
    );
    Ok(())
}
fn progress(value: &Value, last: &mut String, complete: &mut bool) -> Result<()> {
    if let Some(error) = value["error"].as_str() {
        anyhow::bail!("Ollama: {error}");
    }
    if let Some(status) = value["status"].as_str() {
        if status != last {
            println!("  {status}");
            *last = status.to_string();
        }
        if status == "success" {
            *complete = true;
        }
    }
    Ok(())
}

pub async fn ensure_model(endpoint: &str, model: &str, context: u32, role: &str) -> Result<String> {
    let endpoint = native_endpoint(endpoint)?;
    anyhow::ensure!(
        !model.trim().is_empty() && !model.chars().any(char::is_whitespace),
        "Enter one Ollama model tag without spaces"
    );
    anyhow::ensure!(context >= 128, "Context window must be at least 128");
    let models = ensure_running(&endpoint).await?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(3600))
        .build()?;
    if !models.iter().any(|name| same_model(name, model)) {
        println!("Downloading {model}; Ollama resumes interrupted downloads automatically.");
        status_stream(
            client
                .post(format!("{endpoint}/api/pull"))
                .json(&json!({"model":model,"stream":true}))
                .send()
                .await?,
        )
        .await?;
    } else {
        println!("Using installed model {model}.");
    }
    if role == "embedding" {
        return Ok(model.to_string());
    }
    if model.starts_with("get-hired-")
        && model.ends_with(&format!("-{context}:latest"))
        && models.iter().any(|name| name == model)
    {
        return Ok(model.to_string());
    }

    anyhow::ensure!(
        matches!(role, "scoring" | "drafting"),
        "Unknown Ollama role"
    );
    // A deterministic alias pins the configured context, including after daemon restarts.
    // Recreate from the selected base model so changing a model never reuses a stale alias.
    let fingerprint = model.bytes().fold(0xcbf29ce484222325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
    });
    let alias = format!("get-hired-{role}-{fingerprint:016x}-{context}:latest");
    if model == alias && models.iter().any(|name| name == &alias) {
        return Ok(alias);
    }
    println!("Configuring {role} context ({context} tokens)...");
    status_stream(
        client
            .post(format!("{endpoint}/api/create"))
            .json(
                &json!({"model":alias,"from":model,"parameters":{"num_ctx":context},"stream":true}),
            )
            .send()
            .await?,
    )
    .await?;
    Ok(alias)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    #[test]
    fn normalizes_native_endpoint_and_rejects_embedded_credentials() {
        assert_eq!(
            native_endpoint("http://localhost:11434/v1/").unwrap(),
            "http://localhost:11434"
        );
        assert!(native_endpoint("http://secret:token@localhost:11434").is_err());
        assert!(same_model("qwen:latest", "qwen"));
        assert!(!same_model("qwen:14b", "qwen:7b"));
    }
    #[tokio::test]
    async fn missing_model_is_pulled_and_context_is_created_with_native_requests() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            for step in 0..3 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut bytes = vec![0; 8192];
                let n = socket.read(&mut bytes).await.unwrap();
                let req = String::from_utf8_lossy(&bytes[..n]);
                let body = match step {
                    0 => {
                        assert!(req.contains("GET /api/tags"));
                        "{\"models\":[]}"
                    }
                    1 => {
                        assert!(req.contains("POST /api/pull"));
                        assert!(req.contains("qwen-test:1b"));
                        "{\"status\":\"pulling manifest\"}\n{\"status\":\"success\"}\n"
                    }
                    _ => {
                        assert!(req.contains("POST /api/create"));
                        assert!(req.contains("\"num_ctx\":16384"));
                        assert!(req.contains("get-hired-scoring-"));
                        assert!(req.contains("-16384:latest"));
                        "{\"status\":\"success\"}\n"
                    }
                };
                socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
            }
        });
        let selected = ensure_model(&endpoint, "qwen-test:1b", 16384, "scoring")
            .await
            .unwrap();
        assert!(selected.starts_with("get-hired-scoring-"));
        assert!(selected.ends_with("-16384:latest"));
        server.await.unwrap();
    }
}
