#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Dual-role binary: if launched by Chrome/Edge/Brave/Arc Native Messaging (`--native-messaging-host`),
    // run headless stdio-to-127.0.0.1 bridge; otherwise launch the desktop pet GUI!
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--native-messaging-host") {
        pawlink_lib::ipc_hub::run_stdio_native_messaging_proxy();
        return;
    }

    pawlink_lib::run_tauri_app();
}
