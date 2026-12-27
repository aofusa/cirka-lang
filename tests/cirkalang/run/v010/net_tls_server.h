/* The loopback TLS servers of the TLS tests (FEAT-0334,
 * docs/design/20-net-http.md §12.11). Each test's C helper
 * (`net_tls_<name>.c`) includes this file.
 *
 * The keys and certificates are made here, in memory, when a test runs:
 * nothing of them is in git or on disk (except the certificate of the
 * authority that `tls_test_ca_file` writes for the `withCaFile` test, and
 * removes again). A server runs on a thread with blocking OpenSSL calls
 * over `SSL_set_fd`; it blocks SIGPIPE for its own thread only, so that
 * the property "the client does not stop on SIGPIPE" is still tested. */

#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <netinet/in.h>
#include <openssl/err.h>
#include <openssl/evp.h>
#include <openssl/pem.h>
#include <openssl/ssl.h>
#include <openssl/x509v3.h>
#include <pthread.h>
#include <signal.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <strings.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <time.h>
#include <unistd.h>

/* The certificates of the servers (all signed by the test authority,
 * except CERT_SELF). */
enum {
    CERT_GOOD = 0,   /* DNS: good.invalid */
    CERT_IP = 1,     /* IP: the IPv4 loopback address */
    CERT_EXPIRED = 2,
    CERT_FUTURE = 3, /* not valid yet */
    CERT_SELF = 4,   /* self-signed, DNS: good.invalid */
    CERT_CN = 5,     /* CN good.invalid, no subjectAltName */
    CERT_COUNT = 6
};

/* What a server does on each connection. */
enum {
    MODE_LENGTH = 0,     /* reads the request, Content-Length response */
    MODE_CHUNKED = 1,    /* chunked response */
    MODE_NOTIFY = 2,     /* close-delimited, then close_notify */
    MODE_CUT = 3,        /* close-delimited, closed without close_notify */
    MODE_BIG = 4,        /* a body of 26 * 40330 bytes, sent in slow pieces */
    MODE_ECHO_SIZE = 5,  /* answers with the size of the request body and
                            whether its bytes are a..z repeated */
    MODE_HANG_UP = 6,    /* closes right after the handshake */
    MODE_EARLY = 7,      /* answers 413 after the head, closes unread */
    MODE_RECORD = 8,     /* one record of 16384 bytes, then waits */
    MODE_LENGTH_NOTIFY_LESS = 9 /* Content-Length, closed without
                                   close_notify */
};

/* The protocol versions a server accepts. */
enum { VERSIONS_DEFAULT = 0, VERSIONS_TLS12 = 12, VERSIONS_TLS11 = 11 };

#define BIG_REPEAT 40330
#define MAX_SERVERS 16

static EVP_PKEY *ca_key;
static X509 *ca_cert;
static EVP_PKEY *leaf_key;
static X509 *leaves[CERT_COUNT];
static char *ca_pem;
static char *bad_pem;
static char ca_path[512];
static long next_serial = 1;

struct server {
    int listener;
    int port;
    char sni[256]; /* the name the client sent in its last handshake */
    int mode;
    int conns;
    SSL_CTX *ctx;
    pthread_t thread;
    int handshakes;
};

static struct server servers[MAX_SERVERS];
static int server_count;
static pthread_mutex_t sni_lock = PTHREAD_MUTEX_INITIALIZER;

static void record_sni(struct server *sv, SSL *ssl) {
    const char *name = SSL_get_servername(ssl, TLSEXT_NAMETYPE_host_name);
    pthread_mutex_lock(&sni_lock);
    snprintf(sv->sni, sizeof sv->sni, "%s", name != NULL ? name : "none");
    pthread_mutex_unlock(&sni_lock);
}

/* The name the client sent (SNI) in the last handshake of the server on
 * `port`, "none" when it sent none, "" when no handshake was made. The
 * copy in `out` stays valid until the next call. */
const char *tls_test_sni(int port) {
    static char out[256];
    out[0] = 0;
    pthread_mutex_lock(&sni_lock);
    for (int i = 0; i < server_count; i++) {
        if (servers[i].port == port) {
            snprintf(out, sizeof out, "%s", servers[i].sni);
        }
    }
    pthread_mutex_unlock(&sni_lock);
    return out;
}

static int add_ext(X509 *x, X509V3_CTX *v, int nid, const char *value) {
    X509_EXTENSION *e = X509V3_EXT_conf_nid(NULL, v, nid, value);
    if (e == NULL) {
        return -1;
    }
    X509_add_ext(x, e, -1);
    X509_EXTENSION_free(e);
    return 0;
}

/* A certificate for `key`, valid from `from` to `to` seconds from now,
 * signed by `issuer` (itself when NULL), with a subjectAltName `san`
 * (none when NULL). */
static X509 *make_cert(EVP_PKEY *key, const char *cn, X509 *issuer, EVP_PKEY *issuer_key,
                       long from, long to, const char *san, int ca) {
    X509 *x = X509_new();
    if (x == NULL) {
        return NULL;
    }
    X509_set_version(x, 2);
    ASN1_INTEGER_set(X509_get_serialNumber(x), next_serial++);
    X509_gmtime_adj(X509_getm_notBefore(x), from);
    X509_gmtime_adj(X509_getm_notAfter(x), to);
    X509_set_pubkey(x, key);
    X509_NAME *name = X509_get_subject_name(x);
    X509_NAME_add_entry_by_txt(name, "CN", MBSTRING_ASC, (const unsigned char *)cn, -1, -1, 0);
    X509_set_issuer_name(x, issuer != NULL ? X509_get_subject_name(issuer) : name);
    X509V3_CTX v;
    X509V3_set_ctx_nodb(&v);
    X509V3_set_ctx(&v, issuer != NULL ? issuer : x, x, NULL, NULL, 0);
    int bad = add_ext(x, &v, NID_basic_constraints, ca ? "critical,CA:TRUE" : "CA:FALSE");
    if (ca) {
        bad |= add_ext(x, &v, NID_key_usage, "critical,keyCertSign,cRLSign");
    }
    if (san != NULL) {
        bad |= add_ext(x, &v, NID_subject_alt_name, san);
    }
    if (bad != 0 || X509_sign(x, issuer_key != NULL ? issuer_key : key, EVP_sha256()) == 0) {
        X509_free(x);
        return NULL;
    }
    return x;
}

static char *pem_of(X509 *x) {
    BIO *b = BIO_new(BIO_s_mem());
    if (b == NULL || PEM_write_bio_X509(b, x) != 1) {
        BIO_free(b);
        return NULL;
    }
    char *data = NULL;
    long n = BIO_get_mem_data(b, &data);
    char *out = malloc((size_t)n + 1);
    if (out != NULL) {
        memcpy(out, data, (size_t)n);
        out[n] = 0;
    }
    BIO_free(b);
    return out;
}

/* Makes the keys and the certificates: 0, or -1. */
int tls_test_init(void) {
    const long day = 24L * 60 * 60;
    char ip_san[64];
    ca_key = EVP_PKEY_Q_keygen(NULL, NULL, "EC", "P-256");
    leaf_key = EVP_PKEY_Q_keygen(NULL, NULL, "EC", "P-256");
    if (ca_key == NULL || leaf_key == NULL) {
        return -1;
    }
    ca_cert = make_cert(ca_key, "CirkaLang test authority", NULL, NULL, -day, 30 * day, NULL, 1);
    snprintf(ip_san, sizeof ip_san, "IP:%d.%d.%d.%d", 127, 0, 0, 1);
    leaves[CERT_GOOD] =
        make_cert(leaf_key, "good.invalid", ca_cert, ca_key, -day, 30 * day, "DNS:good.invalid", 0);
    leaves[CERT_IP] = make_cert(leaf_key, "loopback", ca_cert, ca_key, -day, 30 * day, ip_san, 0);
    leaves[CERT_EXPIRED] =
        make_cert(leaf_key, "good.invalid", ca_cert, ca_key, -2 * day, -day, "DNS:good.invalid", 0);
    leaves[CERT_FUTURE] =
        make_cert(leaf_key, "good.invalid", ca_cert, ca_key, day, 30 * day, "DNS:good.invalid", 0);
    leaves[CERT_SELF] =
        make_cert(leaf_key, "good.invalid", NULL, NULL, -day, 30 * day, "DNS:good.invalid", 0);
    leaves[CERT_CN] = make_cert(leaf_key, "good.invalid", ca_cert, ca_key, -day, 30 * day, NULL, 0);
    if (ca_cert == NULL) {
        return -1;
    }
    for (int i = 0; i < CERT_COUNT; i++) {
        if (leaves[i] == NULL) {
            return -1;
        }
    }
    ca_pem = pem_of(ca_cert);
    if (ca_pem == NULL) {
        return -1;
    }
    /* The authority, then a copy of it whose base64 is broken. */
    size_t n = strlen(ca_pem);
    bad_pem = malloc(2 * n + 1);
    if (bad_pem == NULL) {
        return -1;
    }
    memcpy(bad_pem, ca_pem, n);
    memcpy(bad_pem + n, ca_pem, n + 1);
    for (size_t i = n + n / 2; i < n + n / 2 + 8; i++) {
        bad_pem[i] = '!';
    }
    return 0;
}

/* The certificate of the authority, as PEM text. */
const char *tls_test_ca_pem(void) { return ca_pem; }

/* The authority, then a broken certificate. */
const char *tls_test_bad_pem(void) { return bad_pem; }

/* The certificate of the authority in a new file under TMPDIR (or /tmp):
 * its path, or "" on failure. `tls_test_finish` removes it. */
const char *tls_test_ca_file(void) {
    const char *dir = getenv("TMPDIR");
    if (dir == NULL || dir[0] == 0) {
        dir = "/tmp";
    }
    snprintf(ca_path, sizeof ca_path, "%s/cirka-tls-ca-XXXXXX", dir);
    int fd = mkstemp(ca_path);
    if (fd < 0) {
        ca_path[0] = 0;
        return ca_path;
    }
    size_t n = strlen(ca_pem);
    if (write(fd, ca_pem, n) != (ssize_t)n) {
        close(fd);
        unlink(ca_path);
        ca_path[0] = 0;
        return ca_path;
    }
    close(fd);
    return ca_path;
}

/* ---- the servers ---- */

static int read_some(SSL *ssl, char *buf, int n) {
    int r = SSL_read(ssl, buf, n);
    return r > 0 ? r : 0;
}

/* Reads the head of a request into `buf` (at most `cap` bytes): the
 * number of bytes read (the head and maybe some of the body), the end of
 * the head in `*head_end`, the Content-Length in `*length`. */
static int read_head(SSL *ssl, char *buf, int cap, int *head_end, long *length) {
    int got = 0;
    *head_end = -1;
    *length = 0;
    while (got < cap - 1) {
        int r = read_some(ssl, buf + got, cap - 1 - got);
        if (r == 0) {
            return got;
        }
        got += r;
        buf[got] = 0;
        char *end = strstr(buf, "\r\n\r\n");
        if (end != NULL) {
            *head_end = (int)(end - buf) + 4;
            char *cl = strcasestr(buf, "\r\ncontent-length:");
            if (cl != NULL && cl < end) {
                *length = strtol(cl + 17, NULL, 10);
            }
            return got;
        }
    }
    return got;
}

static int write_all(SSL *ssl, const char *p, int n) {
    while (n > 0) {
        int w = SSL_write(ssl, p, n);
        if (w <= 0) {
            return -1;
        }
        p += w;
        n -= w;
    }
    return 0;
}

static void pause_ms(long ms) {
    struct timespec t = {ms / 1000, (ms % 1000) * 1000000L};
    nanosleep(&t, NULL);
}

/* Reads the rest of a body of `length` bytes, of which `have` (in `buf`
 * from `from`) were read with the head: whether all bytes are a..z
 * repeated, and the number of bytes in `*total`. */
static int read_body(SSL *ssl, char *buf, int from, int have, long length, long *total) {
    int ok = 1;
    long seen = 0;
    for (int i = 0; i < have; i++, seen++) {
        ok &= (buf[from + i] == 'a' + (char)(seen % 26));
    }
    while (seen < length) {
        int r = read_some(ssl, buf, 16384);
        if (r == 0) {
            break;
        }
        for (int i = 0; i < r; i++, seen++) {
            ok &= (buf[i] == 'a' + (char)(seen % 26));
        }
    }
    *total = seen;
    return ok;
}

static void respond(struct server *sv, SSL *ssl) {
    static const char *alphabet = "abcdefghijklmnopqrstuvwxyz";
    char *buf = malloc(65536);
    char text[256];
    int head_end;
    long length;
    if (buf == NULL) {
        return;
    }
    if (sv->mode == MODE_HANG_UP) {
        free(buf);
        return;
    }
    if (sv->mode == MODE_RECORD) {
        memset(buf, 'r', 16384);
        write_all(ssl, buf, 16384);
        read_some(ssl, buf, 16); /* until the client closes */
        free(buf);
        return;
    }
    int got = read_head(ssl, buf, 65536, &head_end, &length);
    if (head_end < 0) {
        free(buf);
        return;
    }
    switch (sv->mode) {
    case MODE_LENGTH:
    case MODE_LENGTH_NOTIFY_LESS: {
        long total;
        read_body(ssl, buf, head_end, got - head_end, length, &total);
        const char *r = "HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nhello tls";
        write_all(ssl, r, (int)strlen(r));
        break;
    }
    case MODE_CHUNKED: {
        const char *r = "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n"
                        "5\r\nhello\r\n4\r\n tls\r\n0\r\n\r\n";
        write_all(ssl, r, (int)strlen(r));
        break;
    }
    case MODE_NOTIFY:
    case MODE_CUT: {
        const char *r = "HTTP/1.1 200 OK\r\n\r\nhello tls";
        write_all(ssl, r, (int)strlen(r));
        break;
    }
    case MODE_BIG: {
        int n = snprintf(text, sizeof text, "HTTP/1.1 200 OK\r\nContent-Length: %d\r\n\r\n",
                         26 * BIG_REPEAT);
        write_all(ssl, text, n);
        for (int i = 0; i < 2520; i++) {
            memcpy(buf + 26 * i, alphabet, 26);
        }
        /* 16 pieces of 2520 * 26 bytes, then the rest, 10 ms apart. */
        for (int piece = 0; piece < 16; piece++) {
            write_all(ssl, buf, 26 * 2520);
            pause_ms(10);
        }
        write_all(ssl, buf, 26 * (BIG_REPEAT - 16 * 2520));
        break;
    }
    case MODE_ECHO_SIZE: {
        long total;
        int ok = read_body(ssl, buf, head_end, got - head_end, length, &total);
        char body[64];
        int bn = snprintf(body, sizeof body, "%ld %s", total, ok ? "ok" : "bad");
        int n = snprintf(text, sizeof text, "HTTP/1.1 200 OK\r\nContent-Length: %d\r\n\r\n%s", bn,
                         body);
        write_all(ssl, text, n);
        break;
    }
    case MODE_EARLY: {
        const char *r = "HTTP/1.1 413 Payload Too Large\r\nContent-Length: 4\r\n\r\nbig!";
        write_all(ssl, r, (int)strlen(r));
        SSL_shutdown(ssl);
        pause_ms(300); /* the client reads the answer before the reset */
        break;
    }
    default:
        break;
    }
    free(buf);
}

static void *serve_main(void *arg) {
    struct server *sv = arg;
    sigset_t set;
    sigemptyset(&set);
    sigaddset(&set, SIGPIPE);
    pthread_sigmask(SIG_BLOCK, &set, NULL);
    struct timeval tv = {10, 0};
    for (int i = 0; i < sv->conns; i++) {
        int fd = accept(sv->listener, NULL, NULL);
        if (fd < 0) {
            break;
        }
        setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof tv);
        setsockopt(fd, SOL_SOCKET, SO_SNDTIMEO, &tv, sizeof tv);
        SSL *ssl = SSL_new(sv->ctx);
        if (ssl != NULL) {
            SSL_set_fd(ssl, fd);
            if (SSL_accept(ssl) == 1) {
                sv->handshakes++;
                record_sni(sv, ssl);
                respond(sv, ssl);
                if (sv->mode != MODE_CUT && sv->mode != MODE_HANG_UP &&
                    sv->mode != MODE_LENGTH_NOTIFY_LESS && sv->mode != MODE_EARLY) {
                    SSL_shutdown(ssl);
                }
            }
            SSL_free(ssl);
        }
        close(fd);
        ERR_clear_error();
    }
    close(sv->listener);
    ERR_clear_error();
    return NULL;
}

/* Starts a server on the IPv4 loopback address: `mode`, the certificate
 * `cert`, the versions `versions`, for `conns` connections one after the
 * other. Its port, or -1. */
int tls_test_serve(int mode, int cert, int versions, int conns) {
    if (server_count >= MAX_SERVERS || cert < 0 || cert >= CERT_COUNT) {
        return -1;
    }
    struct server *sv = &servers[server_count];
    sv->ctx = SSL_CTX_new(TLS_server_method());
    if (sv->ctx == NULL) {
        return -1;
    }
    if (versions == VERSIONS_TLS12) {
        SSL_CTX_set_max_proto_version(sv->ctx, TLS1_2_VERSION);
    } else if (versions == VERSIONS_TLS11) {
        SSL_CTX_set_security_level(sv->ctx, 0);
        SSL_CTX_set_cipher_list(sv->ctx, "DEFAULT:@SECLEVEL=0");
        SSL_CTX_set_min_proto_version(sv->ctx, TLS1_VERSION);
        SSL_CTX_set_max_proto_version(sv->ctx, TLS1_1_VERSION);
    }
    if (SSL_CTX_use_certificate(sv->ctx, leaves[cert]) != 1 ||
        SSL_CTX_use_PrivateKey(sv->ctx, leaf_key) != 1) {
        SSL_CTX_free(sv->ctx);
        return -1;
    }
    int fd = socket(AF_INET, SOCK_STREAM, 0);
    struct sockaddr_in a;
    socklen_t len = sizeof a;
    int one = 1;
    memset(&a, 0, sizeof a);
    a.sin_family = AF_INET;
    a.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    a.sin_port = 0;
    setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &one, sizeof one);
    if (fd < 0 || bind(fd, (struct sockaddr *)&a, sizeof a) != 0 || listen(fd, 16) != 0 ||
        getsockname(fd, (struct sockaddr *)&a, &len) != 0) {
        if (fd >= 0) {
            close(fd);
        }
        SSL_CTX_free(sv->ctx);
        return -1;
    }
    /* accept gives up too: a client that fails before it connects does
     * not leave tls_test_join waiting. */
    struct timeval accept_limit = {20, 0};
    setsockopt(fd, SOL_SOCKET, SO_RCVTIMEO, &accept_limit, sizeof accept_limit);
    sv->listener = fd;
    sv->port = ntohs(a.sin_port);
    sv->sni[0] = 0;
    sv->mode = mode;
    sv->conns = conns;
    sv->handshakes = 0;
    if (pthread_create(&sv->thread, NULL, serve_main, sv) != 0) {
        close(fd);
        SSL_CTX_free(sv->ctx);
        return -1;
    }
    server_count++;
    return ntohs(a.sin_port);
}

/* Waits for the servers: the number of handshakes that succeeded. */
int tls_test_join(void) {
    int n = 0;
    for (int i = 0; i < server_count; i++) {
        pthread_join(servers[i].thread, NULL);
        SSL_CTX_free(servers[i].ctx);
        n += servers[i].handshakes;
    }
    server_count = 0;
    return n;
}

/* Frees the keys and certificates, and removes the file of the authority. */
void tls_test_finish(void) {
    for (int i = 0; i < CERT_COUNT; i++) {
        X509_free(leaves[i]);
        leaves[i] = NULL;
    }
    X509_free(ca_cert);
    EVP_PKEY_free(ca_key);
    EVP_PKEY_free(leaf_key);
    free(ca_pem);
    free(bad_pem);
    if (ca_path[0] != 0) {
        unlink(ca_path);
        ca_path[0] = 0;
    }
}
