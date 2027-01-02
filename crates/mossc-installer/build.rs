fn main() {
    // 安装程序沿用主程序的小麦图标，不引入额外资源文件。
    println!("cargo:rerun-if-changed=../mossc-ui/assets/mossc.ico");
    println!("cargo:rerun-if-changed=../mossc-ui/assets/mossc.rc");
    #[cfg(windows)]
    {
        embed_resource::compile("../mossc-ui/assets/mossc.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("嵌入安装程序图标资源失败");
    }
}