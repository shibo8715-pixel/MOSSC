fn main() {
    println!("cargo:rerun-if-changed=assets/mossc.ico");
    println!("cargo:rerun-if-changed=assets/mossc.rc");
    #[cfg(windows)]
    {
        // 把小麦图标嵌入 Windows 可执行程序资源（不涉及任何第三方原件）。
        embed_resource::compile("assets/mossc.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("嵌入应用图标资源失败");
    }
}