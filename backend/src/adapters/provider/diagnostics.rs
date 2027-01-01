use serde_json::{Map, Value};
use tracing::Level;

pub(super) struct ProviderDiagnostics<'a> {
    provider_id: &'a str,
    provider_version: &'a str,
    process_instance_id: &'a str,
    oversized: u64,
}

impl<'a> ProviderDiagnostics<'a> {
    pub fn new(
        provider_id: &'a str,
        provider_version: &'a str,
        process_instance_id: &'a str,
    ) -> Self {
        Self {
            provider_id,
            provider_version,
            process_instance_id,
            oversized: 0,
        }
    }

    pub fn record(&self, line: &[u8]) {
        if line.iter().all(u8::is_ascii_whitespace) {
            return;
        }
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let text = String::from_utf8_lossy(line);
        let mut context = serde_json::from_slice::<Map<String, Value>>(line).unwrap_or_default();
        let mut fields = match context.remove("fields") {
            Some(Value::Object(fields)) => fields,
            Some(value) => {
                context.insert("fields".into(), value);
                Map::new()
            }
            None => Map::new(),
        };
        let mut take_field =
            |key| take_string(&mut context, key).or_else(|| take_string(&mut fields, key));
        let message = take_field("message").or_else(|| take_field("msg"));
        let mut level = Level::WARN;
        let (target, event, operation, failure, request_id) = if message.is_some() {
            if let Some(parsed) = context
                .get("level")
                .and_then(Value::as_str)
                .and_then(named_level)
            {
                level = parsed;
                context.remove("level");
            }
            let mut take_field =
                |key| take_string(&mut context, key).or_else(|| take_string(&mut fields, key));
            (
                take_field("target"),
                take_field("event.name"),
                take_field("provider.operation"),
                take_field("failure.code"),
                take_field("request.id"),
            )
        } else {
            context.clear();
            fields.clear();
            (None, None, None, None, None)
        };
        if !fields.is_empty() {
            context.insert("fields".into(), Value::Object(fields));
        }
        let context =
            (!context.is_empty()).then(|| tracing::field::display(Value::Object(context)));
        let message = message.as_deref().unwrap_or(&text);
        macro_rules! emit {
            ($level:expr) => {
                tracing::event!(
                    target: "trakkin::provider",
                    $level,
                    event.name = "provider.stderr",
                    provider.id = self.provider_id,
                    provider.version = self.provider_version,
                    process.instance.id = self.process_instance_id,
                    provider.target = target.as_deref(),
                    provider.event = event.as_deref(),
                    provider.operation = operation.as_deref(),
                    failure.code = failure.as_deref(),
                    provider.request.id = request_id.as_deref(),
                    provider.context = context,
                    message = message
                )
            };
        }
        match level {
            Level::ERROR => emit!(Level::ERROR),
            Level::WARN => emit!(Level::WARN),
            Level::INFO => emit!(Level::INFO),
            Level::DEBUG => emit!(Level::DEBUG),
            Level::TRACE => emit!(Level::TRACE),
        }
    }

    pub fn omit_oversized(&mut self, bytes: usize) {
        self.oversized = self.oversized.saturating_add(1);
        if self.oversized == 1 {
            tracing::event!(
                target: "trakkin::provider",
                Level::WARN,
                event.name = "provider.diagnostic_oversized",
                provider.id = self.provider_id,
                provider.version = self.provider_version,
                process.instance.id = self.process_instance_id,
                diagnostic.bytes = bytes,
                "oversized provider stderr line omitted"
            );
        }
    }

    pub fn finish(&self) {
        if self.oversized > 1 {
            tracing::event!(
                target: "trakkin::provider",
                Level::WARN,
                event.name = "provider.diagnostics_omitted",
                provider.id = self.provider_id,
                provider.version = self.provider_version,
                process.instance.id = self.process_instance_id,
                diagnostic.oversized = self.oversized,
                "oversized provider stderr lines omitted"
            );
        }
    }
}

fn take_string(fields: &mut Map<String, Value>, name: &str) -> Option<String> {
    if !fields.get(name)?.is_string() {
        return None;
    }
    let Value::String(value) = fields.remove(name)? else {
        return None;
    };
    Some(value)
}

fn named_level(value: &str) -> Option<Level> {
    match value.trim().to_ascii_lowercase().as_str() {
        "trace" => Some(Level::TRACE),
        "debug" => Some(Level::DEBUG),
        "info" | "notice" => Some(Level::INFO),
        "warn" | "warning" => Some(Level::WARN),
        "error" | "fatal" | "critical" => Some(Level::ERROR),
        _ => None,
    }
}
