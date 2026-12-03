use std::{env, fs, path::PathBuf, process::Command};

fn resource_compiler() -> PathBuf {
    if let Some(path) = env::var_os("VNC_RC") {
        return path.into();
    }
    if let Some(programs) = env::var_os("ProgramFiles(x86)") {
        if let Ok(dirs) = fs::read_dir(PathBuf::from(programs).join("Windows Kits/10/bin")) {
            let mut versions: Vec<_> = dirs.flatten().map(|entry| entry.path()).collect();
            versions.sort();
            for version in versions.into_iter().rev() {
                let path = version.join("x64/rc.exe");
                if path.is_file() {
                    return path;
                }
            }
        }
    }
    "rc.exe".into()
}

fn main() {
    let dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let product = env::var("VNC_LAUNCHER_PRODUCT").unwrap_or_else(|_| "gateway".into());
    assert!(matches!(product.as_str(), "agent" | "gateway"));
    let icon = dir.join(format!("assets/{product}.ico"));
    let source = output.join("launcher.rc");
    let compiled = output.join("launcher.res");

    println!("cargo:rerun-if-env-changed=VNC_RC");
    println!("cargo:rerun-if-env-changed=VNC_LAUNCHER_PRODUCT");
    println!("cargo:rerun-if-changed=app.manifest");
    println!("cargo:rerun-if-changed=assets/about.rc");
    println!("cargo:rerun-if-changed={}", icon.display());
    let name = match product.as_str() {
        "agent" => "EZ_VNC-Agent",
        "gateway" => "EZ_VNC-Gateway",
        _ => unreachable!(),
    };
    let workspace_template = dir.join(format!("../../../{name}/config.example.json"));
    let template = if workspace_template.is_file() {
        workspace_template
    } else {
        dir.join("../../config.example.json")
    };
    println!("cargo:rerun-if-changed={}", template.display());
    fs::copy(&template, output.join("default-config.json"))
        .unwrap_or_else(|error| panic!("Could not embed {}: {error}", template.display()));
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let numeric = format!("{},0", version.replace('.', ","));
    let icon = icon.to_string_lossy().replace('\\', "/");
    let mut resource = format!(
        r#"LANGUAGE 0, 0
1 ICON "{icon}"
1 VERSIONINFO
 FILEVERSION {numeric}
 PRODUCTVERSION {numeric}
 FILEOS 0x00040004
 FILETYPE 0x00000001
BEGIN
 BLOCK "StringFileInfo"
 BEGIN
  BLOCK "040904b0"
  BEGIN
   VALUE "FileDescription", "{name}\0"
   VALUE "FileVersion", "{version}\0"
   VALUE "ProductName", "{name}\0"
   VALUE "ProductVersion", "{version}\0"
   VALUE "OriginalFilename", "{name}.exe\0"
  END
 END
 BLOCK "VarFileInfo"
 BEGIN
  VALUE "Translation", 0x0409, 1200
 END
END
"#
    );
    resource.push_str(include_str!("assets/about.rc"));
    fs::write(&source, resource).unwrap();
    let status = Command::new(resource_compiler())
        .arg("/nologo")
        .arg(format!("/fo{}", compiled.display()))
        .arg(source)
        .status()
        .expect("Windows SDK rc.exe is required to embed the launcher icon");
    assert!(
        status.success(),
        "Could not compile the {product} icon resource"
    );
    println!("cargo:rustc-link-arg=/MANIFEST:EMBED");
    println!(
        "cargo:rustc-link-arg=/MANIFESTINPUT:{}",
        dir.join("app.manifest").display()
    );
    println!("cargo:rustc-link-arg={}", compiled.display());
}
