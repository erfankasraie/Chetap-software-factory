use std::{
    error::Error,
    io,
    sync::{
        Mutex,
        mpsc::{self, Receiver, Sender, SyncSender},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use tauri::{Manager, RunEvent};

const LOCAL_SERVICE_PORT: u16 = 43_821;
const SERVICE_START_TIMEOUT: Duration = Duration::from_secs(30);

#[tauri::command]
fn supports_in_app_updates() -> bool {
    !cfg!(target_os = "linux") || std::env::var_os("APPIMAGE").is_some()
}

struct DesktopService {
    shutdown: Mutex<Option<Sender<()>>>,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl DesktopService {
    fn stop(&self) {
        let shutdown = self
            .shutdown
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(shutdown) = shutdown {
            let _ = shutdown.send(());
        }

        let worker = self
            .worker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(worker) = worker {
            let _ = worker.join();
        }
    }
}

fn start_local_service() -> Result<DesktopService, Box<dyn Error>> {
    if let Ok(configured_port) = std::env::var("CHETAP_FACTORY_LOCAL_PORT") {
        let configured_port = configured_port.parse::<u16>()?;
        if configured_port != LOCAL_SERVICE_PORT {
            return Err(format!(
                "Desktop requires CHETAP_FACTORY_LOCAL_PORT={LOCAL_SERVICE_PORT} because the Console and OAuth callback use the fixed local API port."
            )
            .into());
        }
    }

    let (ready_tx, ready_rx) = mpsc::sync_channel(1);
    let (shutdown_tx, shutdown_rx) = mpsc::channel();

    let worker = thread::Builder::new()
        .name("chetap-factory-local-service".to_owned())
        .spawn(move || run_local_service(ready_tx, shutdown_rx))?;

    match ready_rx.recv_timeout(SERVICE_START_TIMEOUT) {
        Ok(Ok(address)) if address.port() == LOCAL_SERVICE_PORT => Ok(DesktopService {
            shutdown: Mutex::new(Some(shutdown_tx)),
            worker: Mutex::new(Some(worker)),
        }),
        Ok(Ok(address)) => {
            let _ = shutdown_tx.send(());
            let _ = worker.join();
            Err(io::Error::other(format!(
                "Local service bound unexpected port {}.",
                address.port()
            ))
            .into())
        }
        Ok(Err(message)) => {
            let _ = worker.join();
            Err(io::Error::other(message).into())
        }
        Err(error) => {
            let _ = shutdown_tx.send(());
            let _ = worker.join();
            Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("Local service did not become ready: {error}"),
            )
            .into())
        }
    }
}

fn run_local_service(
    ready: SyncSender<Result<std::net::SocketAddr, String>>,
    shutdown: Receiver<()>,
) {
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            let _ = ready.send(Err(format!("Could not start the local runtime: {error}")));
            return;
        }
    };

    runtime.block_on(async move {
        let service = match chetap_factory_local_service::start_from_env().await {
            Ok(service) => service,
            Err(error) => {
                let _ = ready.send(Err(format!("Could not start the local API: {error}")));
                return;
            }
        };

        let address = service.local_addr();
        if ready.send(Ok(address)).is_err() {
            let _ = service.shutdown().await;
            return;
        }

        // The blocking channel wait is isolated to this dedicated runtime
        // thread. The service itself continues on the runtime's worker pool.
        let _ = shutdown.recv();
        if let Err(error) = service.shutdown().await {
            eprintln!("Chetap Factory local service shutdown failed: {error}");
        }
    });
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![supports_in_app_updates])
        .setup(|app| {
            let service = start_local_service()?;
            app.manage(service);
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("failed to build Chetap Software Factory Desktop")
        .run(|app_handle, event| {
            if matches!(event, RunEvent::Exit) {
                app_handle.state::<DesktopService>().stop();
            }
        });
}
