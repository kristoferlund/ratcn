use std::io;

fn main() -> io::Result<()> {
    demo_shared::run(command_palette::App::new())
}
