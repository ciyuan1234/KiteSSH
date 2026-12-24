FROM debian:bookworm-slim

RUN apt-get update && apt-get install -y --no-install-recommends \
    openssh-server \
    procps \
    iproute2 \
    python3 \
    ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && mkdir -p /var/run/sshd

# Test-only user with known password & authorized key
RUN useradd -m -s /bin/bash ops \
    && echo "ops:kitessh-test-pass" | chpasswd \
    && mkdir -p /home/ops/.ssh \
    && chmod 700 /home/ops/.ssh

COPY keys/test_ed25519.pub /home/ops/.ssh/authorized_keys
RUN chown -R ops:ops /home/ops/.ssh && chmod 600 /home/ops/.ssh/authorized_keys

RUN sed -i 's/#PasswordAuthentication yes/PasswordAuthentication yes/' /etc/ssh/sshd_config \
    && sed -i 's/#PubkeyAuthentication yes/PubkeyAuthentication yes/' /etc/ssh/sshd_config \
    && sed -i 's/#AllowTcpForwarding yes/AllowTcpForwarding yes/' /etc/ssh/sshd_config \
    && echo "AllowTcpForwarding yes" >> /etc/ssh/sshd_config \
    && echo "PermitOpen any" >> /etc/ssh/sshd_config \
    && ssh-keygen -A

COPY sshd-debian/entrypoint.sh /entrypoint.sh
RUN chmod +x /entrypoint.sh

EXPOSE 22
CMD ["/entrypoint.sh"]
