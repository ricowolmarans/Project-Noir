fn main() {
    #[cfg(windows)]
    winresource::WindowsResource::new().set_icon("packaging/noir.ico").compile().expect("icon");
}
