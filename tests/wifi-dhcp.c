/* Servidor DHCP mínimo del banco de pruebas de Wi-Fi: responde en una interfaz
 * con una sola dirección fija. Uso: wifi-dhcp IFAZ SERVIDOR CLIENTE */
#include <arpa/inet.h>
#include <net/if.h>
#include <netinet/in.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <unistd.h>

static int put(uint8_t *at, int code, int length, const void *value) {
    at[0] = code; at[1] = length; memcpy(at + 2, value, length);
    return length + 2;
}

int main(int argc, char **argv) {
    if (argc != 4) return 2;
    struct in_addr server, client;
    if (!inet_aton(argv[2], &server) || !inet_aton(argv[3], &client)) return 2;
    int fd = socket(AF_INET, SOCK_DGRAM, 0);
    int one = 1;
    setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &one, sizeof one);
    setsockopt(fd, SOL_SOCKET, SO_BROADCAST, &one, sizeof one);
    if (setsockopt(fd, SOL_SOCKET, SO_BINDTODEVICE, argv[1], strlen(argv[1])) != 0) { perror("device"); return 1; }
    struct sockaddr_in local = { .sin_family = AF_INET, .sin_port = htons(67) };
    if (bind(fd, (struct sockaddr *)&local, sizeof local) != 0) { perror("bind"); return 1; }
    puts("CAIRN_WIFI_DHCP_READY"); fflush(stdout);
    for (;;) {
        uint8_t packet[1500];
        ssize_t size = recv(fd, packet, sizeof packet, 0);
        if (size < 240 || packet[0] != 1 || memcmp(packet + 236, "\x63\x82\x53\x63", 4) != 0) continue;
        int type = 0;
        for (ssize_t at = 240; at + 1 < size && packet[at] != 255;) {
            if (packet[at] == 0) { at++; continue; }
            if (packet[at] == 53 && packet[at + 1] == 1) type = packet[at + 2];
            at += 2 + packet[at + 1];
        }
        if (type != 1 && type != 3) continue;
        uint8_t reply[548] = {0};
        memcpy(reply, packet, 236);
        reply[0] = 2;
        memcpy(reply + 16, &client, 4);
        memcpy(reply + 20, &server, 4);
        memcpy(reply + 236, "\x63\x82\x53\x63", 4);
        int at = 240;
        uint8_t kind = type == 1 ? 2 : 5;
        uint32_t lease = htonl(3600);
        struct in_addr mask = { htonl(0xffffff00) };
        at += put(reply + at, 53, 1, &kind);
        at += put(reply + at, 54, 4, &server);
        at += put(reply + at, 51, 4, &lease);
        at += put(reply + at, 1, 4, &mask);
        at += put(reply + at, 3, 4, &server);
        at += put(reply + at, 6, 4, &server);
        reply[at++] = 255;
        struct sockaddr_in to = { .sin_family = AF_INET, .sin_port = htons(68), .sin_addr = { INADDR_BROADCAST } };
        sendto(fd, reply, sizeof reply, 0, (struct sockaddr *)&to, sizeof to);
        printf("CAIRN_WIFI_DHCP_%s\n", type == 1 ? "OFFER" : "ACK"); fflush(stdout);
    }
}
