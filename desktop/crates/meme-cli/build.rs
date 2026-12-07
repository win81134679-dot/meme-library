#[path = "../../build/windows_resource.rs"]
mod windows_resource;

fn main() {
    windows_resource::check_version();
    windows_resource::embed("梗圖庫命令列");
}
