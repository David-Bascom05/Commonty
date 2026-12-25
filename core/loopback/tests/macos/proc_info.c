/* What owner.rs reads of a macOS socket_fdinfo, from the real <sys/proc_info.h>: the Mac platform
   job compiles and runs this and the test compares each line with the constants there */
#include <stddef.h>
#include <stdio.h>
#include <sys/proc_info.h>

#define P(name, v) printf("%s=%zu\n", name, (size_t)(v))

int main(void) {
    P("socket_fdinfo", sizeof(struct socket_fdinfo));
    P("soi_family", offsetof(struct socket_fdinfo, psi.soi_family));
    P("soi_kind", offsetof(struct socket_fdinfo, psi.soi_kind));
    P("soi_proto", offsetof(struct socket_fdinfo, psi.soi_proto));
    P("fport", offsetof(struct in_sockinfo, insi_fport));
    P("lport", offsetof(struct in_sockinfo, insi_lport));
    P("faddr", offsetof(struct in_sockinfo, insi_faddr));
    P("laddr", offsetof(struct in_sockinfo, insi_laddr));
    P("v4_in_addr", offsetof(struct in4in6_addr, i46a_addr4));
    /* the TCP view starts with the in_sockinfo */
    P("tcp_ini", offsetof(struct tcp_sockinfo, tcpsi_ini));
    P("kind_tcp", SOCKINFO_TCP);
    P("af_inet", 2);
    return 0;
}
