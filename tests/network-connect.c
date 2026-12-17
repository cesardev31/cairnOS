/* Comprobación de red como usuario sin capacidades; no envía datos:
 * un servidor en 127.0.0.1 (lo que usan los programas que se hablan por localhost),
 * DNS y conexión TCP hacia fuera. */
#include <netdb.h>
#include <netinet/in.h>
#include <stdio.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <unistd.h>

/* Escucha en un puerto libre de 127.0.0.1, se conecta y acepta. */
static int loopback(void) {
    struct sockaddr_in address = { .sin_family = AF_INET, .sin_addr.s_addr = htonl(INADDR_LOOPBACK) };
    socklen_t length = sizeof address;
    int server = socket(AF_INET, SOCK_STREAM | SOCK_CLOEXEC, 0);
    int client = socket(AF_INET, SOCK_STREAM | SOCK_CLOEXEC, 0);
    int ok = server >= 0 && client >= 0 &&
        bind(server, (struct sockaddr *)&address, sizeof address) == 0 && listen(server, 1) == 0 &&
        getsockname(server, (struct sockaddr *)&address, &length) == 0 &&
        connect(client, (struct sockaddr *)&address, sizeof address) == 0;
    int accepted = ok ? accept(server, NULL, NULL) : -1;
    if (accepted >= 0) close(accepted);
    if (client >= 0) close(client);
    if (server >= 0) close(server);
    return accepted >= 0;
}

int main(void) {
    if (!loopback()) return 1;
    puts("CAIRN_LOOPBACK_OK");
    struct addrinfo hints = { .ai_family = AF_INET, .ai_socktype = SOCK_STREAM };
    struct addrinfo *addresses = NULL;
    if (getaddrinfo("example.com", "443", &hints, &addresses) != 0) return 1;
    puts("CAIRN_DNS_RESOLUTION_OK");
    int connected = 0;
    for (struct addrinfo *address = addresses; address; address = address->ai_next) {
        int fd = socket(address->ai_family, SOCK_STREAM | SOCK_CLOEXEC, 0);
        if (fd < 0) continue;
        struct timeval timeout = { .tv_sec = 5 };
        if (setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &timeout, sizeof timeout) == 0 &&
            connect(fd, address->ai_addr, address->ai_addrlen) == 0) connected = 1;
        close(fd);
        if (connected) break;
    }
    freeaddrinfo(addresses);
    if (!connected) return 1;
    puts("CAIRN_TCP_CONNECT_OK");
    return 0;
}
