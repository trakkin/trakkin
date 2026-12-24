use std::{fs, io};

fn main() -> io::Result<()> {
    let output = trakkin_web::export_openapi(&trakkin::http::openapi())?;
    let policy = serde_json::to_string_pretty(&trakkin::services::sync::policy_contract())?;
    fs::write(
        output.with_file_name("policy.ts"),
        format!("export const policy = {policy} as const;\n"),
    )
}
