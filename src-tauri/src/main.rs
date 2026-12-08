#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    #[cfg(target_os = "linux")]
    {
        // No KDE Plasma Wayland (SteamOS Desktop Mode), rodar via XWayland permite:
        // 1) Posicionar a Gota (Droplet) exatamente no topo central do monitor;
        // 2) Ativar o blur real do compositor KWin (_KDE_NET_WM_BLUR_BEHIND_REGION).
        // 3) No Gaming Mode (gamescope) o XWayland é exposto em DISPLAY=:0/:1 e lida perfeitamente com
        //    a janela Hub em fullscreen X11 — por isso mantemos x11 sempre que DISPLAY existir.
        //    A detecção do modo em si fica em `syncsystems_lib::is_gaming_mode()`.
        if std::env::var_os("GDK_BACKEND").is_none() && std::env::var_os("DISPLAY").is_some() {
            std::env::set_var("GDK_BACKEND", "x11");
        }
    }

    syncsystems_lib::run()
}
