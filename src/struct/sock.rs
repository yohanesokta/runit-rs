pub struct UnixsockProtocol {
    pub task: String,
    pub service: String
}
pub struct  SocketReturn {
    pub status : bool,
    pub message : String,
    pub log_path : Option<String>,
}