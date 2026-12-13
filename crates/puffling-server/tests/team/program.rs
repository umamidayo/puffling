//! The built program, as a host would run it.
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};

pub struct Program {
    pub child: Child,
    pub port: u16,
    /// The code of the owner's link, if it printed one.
    pub code: Option<String>,
}

pub fn command(folder: &Path, words: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_puffling-server")).arg("--folder").arg(folder).args(words).output().unwrap()
}

pub fn code_in(text: &str) -> Option<String> {
    Some(text.split_once("/join/")?.1.chars().take_while(char::is_ascii_hexdigit).collect())
}

impl Program {
    pub fn start(folder: &Path) -> Program {
        Program::start_on(folder, 0)
    }

    pub fn start_on(folder: &Path, port: u16) -> Program {
        let mut c = Command::new(env!("CARGO_BIN_EXE_puffling-server"));
        c.arg("--folder").arg(folder).args(["--port", &port.to_string()]).stdout(Stdio::piped());
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut c, 0x200); // its own group, for `stop`
        let mut child = c.spawn().unwrap();
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines().map_while(Result::ok);
        let mut code = None;
        let port = loop {
            let line = lines.next().expect("the server ended");
            code = code.or(code_in(&line));
            if let Some((_, rest)) = line.split_once("on port ") {
                break rest.split(',').next().unwrap().parse().unwrap();
            }
        };
        // Read on, or the server would wait to be heard.
        std::thread::spawn(move || lines.for_each(drop));
        Program { child, port, code }
    }

    /// As with a power cut.
    pub fn kill(&mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
    }

    /// As the system asks programs to stop. Gives whether it ended well.
    pub fn stop(mut self) -> bool {
        #[cfg(windows)]
        {
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn GenerateConsoleCtrlEvent(event: u32, group: u32) -> i32;
            }
            // SAFETY: plain numbers; 1 is Ctrl+Break, for the group made in `start`.
            assert_ne!(unsafe { GenerateConsoleCtrlEvent(1, self.child.id()) }, 0);
        }
        #[cfg(unix)]
        assert!(Command::new("sh").args(["-c", &format!("kill {}", self.child.id())]).status().unwrap().success());
        self.child.wait().unwrap().success()
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
