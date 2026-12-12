fn main() {

println!("Query or send control commands to the runit-rs service manager\n");

println!("Unit Commands:");
println!("  list-units                  List active services");
println!("  list-unit-files             List installed service definitions");
println!("  status [UNIT...]            Show service status");
println!("  start UNIT...               Start one or more services");
println!("  stop UNIT...                Stop one or more services");
println!("  restart UNIT...             Restart one or more services");
println!("  reload UNIT...              Reload service configuration");
println!("  enable UNIT...              Enable services at startup");
println!("  disable UNIT...             Disable services at startup");
println!("  cat UNIT                    Show service configuration");
println!("  edit UNIT                   Edit service configuration");
println!("  is-active UNIT...            Check whether services are active");
println!("  is-enabled UNIT...           Check whether services are enabled");

println!("\nManager Commands:");
println!("  daemon-reload               Reload service definitions");
println!("  daemon-status               Show manager status");
println!("  daemon-stop                 Stop the service manager");

println!("\nMonitoring Commands:");
println!("  list-processes              List managed processes");
println!("  logs UNIT                   Show service logs");
println!("  logs UNIT --follow          Follow service logs");
println!("  reset-failed [UNIT...]      Reset service failure state");

println!("\nOptions:");
println!("  -h, --help                  Show this help message");
println!("  -V, --version               Show version information");

}