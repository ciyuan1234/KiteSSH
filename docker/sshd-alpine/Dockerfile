FROM alpine:3.21

RUN apk add --no-cache openssh openssh-sftp-server netcat-openbsd \
    && ssh-keygen -A \
    && adduser -D -s /bin/sh ops \
    && echo "ops:kitessh-test-pass" | chpasswd \
    && mkdir -p /home/ops/.ssh \
    && chmod 700 /home/ops/.ssh

COPY keys/test_ed25519.pub /home/ops/.ssh/authorized_keys
RUN chown -R ops:ops /home/ops/.ssh && chmod 600 /home/ops/.ssh/authorized_keys

RUN sed -i 's/#PasswordAuthentication yes/PasswordAuthentication yes/' /etc/ssh/sshd_config \
    && sed -i 's/#PubkeyAuthentication yes/PubkeyAuthentication yes/' /etc/ssh/sshd_config \
    && sed -i 's/AllowTcpForwarding no/AllowTcpForwarding yes/' /etc/ssh/sshd_config \
    && echo "AllowTcpForwarding yes" >> /etc/ssh/sshd_config \
    && echo "GatewayPorts no" >> /etc/ssh/sshd_config \
    && echo "Subsystem sftp /usr/lib/ssh/sftp-server" >> /etc/ssh/sshd_config

EXPOSE 22
CMD ["/usr/sbin/sshd", "-D", "-e"]
