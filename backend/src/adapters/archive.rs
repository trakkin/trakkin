use crate::error::{ApplicationError, ApplicationErrorCode};

pub(super) fn validate_native_executable(
    bytes: &[u8],
    platform: &str,
) -> Result<(), ApplicationError> {
    use goblin::elf::{Elf, header, program_header};
    let invalid = || {
        ApplicationError::new(
            ApplicationErrorCode::InvalidProviderData,
            "provider payload must be a static native executable for the selected architecture",
        )
    };
    let elf = Elf::parse(bytes).map_err(|_| invalid())?;
    let machine = match platform {
        "linux/amd64" => header::EM_X86_64,
        "linux/arm64" => header::EM_AARCH64,
        _ => return Err(invalid()),
    };
    if !elf.is_64
        || !elf.little_endian
        || elf.header.e_machine != machine
        || !matches!(elf.header.e_type, header::ET_EXEC | header::ET_DYN)
        || elf.interpreter.is_some()
        || !elf.libraries.is_empty()
        || elf.program_headers.iter().any(|segment| {
            segment
                .p_offset
                .checked_add(segment.p_filesz)
                .is_none_or(|end| end > bytes.len() as u64)
        })
        || !elf.program_headers.iter().any(|segment| {
            segment.p_type == program_header::PT_LOAD
                && segment.p_flags & program_header::PF_X != 0
                && elf.entry >= segment.p_vaddr
                && segment
                    .p_vaddr
                    .checked_add(segment.p_memsz)
                    .is_some_and(|end| elf.entry < end)
        })
    {
        return Err(invalid());
    }
    Ok(())
}

#[cfg(all(
    test,
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
mod tests {
    use super::*;

    fn executable(static_runtime: bool) -> Vec<u8> {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("entry.c");
        let binary = directory.path().join("provider");
        std::fs::write(&source, "void _start(void) { for (;;) {} }\n").unwrap();
        let mut compiler = std::process::Command::new("cc");
        compiler.args(["-nostdlib", "-Wl,-e,_start"]);
        if static_runtime {
            compiler.arg("-static");
        }
        let output = compiler
            .arg(&source)
            .arg("-o")
            .arg(&binary)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        std::fs::read(binary).unwrap()
    }

    #[test]
    fn validates_real_static_elf_architecture_and_rejects_dynamic_payloads() {
        let platform = if cfg!(target_arch = "x86_64") {
            "linux/amd64"
        } else {
            "linux/arm64"
        };
        let wrong = if cfg!(target_arch = "x86_64") {
            "linux/arm64"
        } else {
            "linux/amd64"
        };
        let native = executable(true);
        validate_native_executable(&native, platform).unwrap();
        assert!(validate_native_executable(&native, wrong).is_err());
        assert!(validate_native_executable(&executable(false), platform).is_err());
        assert!(validate_native_executable(b"not an executable", platform).is_err());
        assert!(validate_native_executable(&native[..64], platform).is_err());
    }
}
