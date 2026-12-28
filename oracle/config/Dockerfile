FROM ubuntu:24.04
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends clang lld \
    libboost-all-dev libeigen3-dev libcereal-dev libtbb-dev libssl-dev libexpat1-dev libpng-dev libjpeg-dev zlib1g-dev \
    && rm -rf /var/lib/apt/lists/*
