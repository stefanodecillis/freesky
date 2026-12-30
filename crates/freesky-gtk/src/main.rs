fn main() -> gtk4::glib::ExitCode {
    freesky_gtk::updates::start_newer().unwrap_or_else(freesky_gtk::app::run)
}
