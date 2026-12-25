//! The unix-socket listener for the operator API.

use std::fs;
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::Duration;

use crate::api::App;
use crate::http;

const CONNECTION_TIMEOUT: Duration = Duration::from_secs(10);

/// Run the API until the listener fails.
pub fn serve(config_path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut app = App::open(config_path)?;
    let socket = app.socket_path();
    let Some(run_dir) = socket.parent() else {
        return Err("api socket has no parent".into());
    };
    if !run_dir.is_dir() {
        return Err(format!("run dir {} missing (run init)", run_dir.display()).into());
    }
    prepare_socket(&socket)?;
    let listener = UnixListener::bind(&socket)?;
    fs::set_permissions(&socket, fs::Permissions::from_mode(0o660))?;
    eprintln!("r3panel: serving on {}", socket.display());
    for stream in listener.incoming() {
        match stream {
            Ok(mut stream) => handle_connection(&mut app, &mut stream),
            Err(error) => eprintln!("r3panel api: accept: {error}"),
        }
    }
    Ok(())
}

fn prepare_socket(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.file_type().is_socket() => {
            fs::remove_file(path)?;
        }
        Ok(_) => return Err(format!("{} exists and is not a socket", path.display()).into()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    Ok(())
}

fn handle_connection(app: &mut App, stream: &mut UnixStream) {
    let _ = stream.set_read_timeout(Some(CONNECTION_TIMEOUT));
    let _ = stream.set_write_timeout(Some(CONNECTION_TIMEOUT));
    match http::read_request(stream) {
        Ok(request) => {
            let method = request.method.clone();
            let path = request.path.clone();
            let response = app.handle(request);
            eprintln!("{} {} {}", method, path, response.status);
            let _ = http::write_response(stream, &response);
        }
        Err(error) => {
            if let Some(response) = error.response() {
                let _ = http::write_response(stream, &response);
            }
            if !matches!(error, http::HttpError::Io(_)) {
                eprintln!("r3panel api: {error:?}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_regular_file_is_not_a_stale_socket() {
        let path = std::env::temp_dir().join(format!("r3panel-sock-{}", std::process::id()));
        let _ = fs::remove_file(&path);
        fs::write(&path, "").unwrap();
        assert!(prepare_socket(&path).is_err());
        let _ = fs::remove_file(&path);
    }
}
