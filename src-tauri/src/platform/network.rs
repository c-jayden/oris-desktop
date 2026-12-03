// Enumerate active local IPv4 interfaces; listing an address is not a reachability claim.
use serde_json::Value;
#[cfg(target_os = "macos")]
pub fn addresses(port: u16) -> Vec<Value> {
    let mut output = Vec::new();
    let mut head = std::ptr::null_mut();
    if unsafe { libc::getifaddrs(&mut head) } != 0 {
        return output;
    }
    let mut current = head;
    while !current.is_null() {
        let entry = unsafe { &*current };
        let flags = entry.ifa_flags as i32;
        if !entry.ifa_addr.is_null()
            && unsafe { (*entry.ifa_addr).sa_family as i32 } == libc::AF_INET
            && flags & libc::IFF_UP != 0
            && flags & libc::IFF_RUNNING != 0
            && flags & libc::IFF_LOOPBACK == 0
        {
            let addr = unsafe { &*(entry.ifa_addr as *const libc::sockaddr_in) };
            let ip = std::net::Ipv4Addr::from(u32::from_be(addr.sin_addr.s_addr));
            if !ip.is_unspecified() && !ip.is_loopback() && !ip.is_multicast() {
                let name = unsafe { std::ffi::CStr::from_ptr(entry.ifa_name) }
                    .to_string_lossy()
                    .into_owned();
                output.push(serde_json::json!({"interface":name,"address":ip.to_string(),"url":format!("http://{ip}:{port}"),"private":ip.is_private()}));
            }
        }
        current = entry.ifa_next;
    }
    unsafe {
        libc::freeifaddrs(head);
    }
    output.sort_by_key(|v| format!("{}:{}", v["interface"], v["address"]));
    output.dedup();
    output
}
#[cfg(not(target_os = "macos"))]
pub fn addresses(_port: u16) -> Vec<Value> {
    vec![]
}
