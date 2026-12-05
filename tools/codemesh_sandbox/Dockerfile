# Supply a locally available, reviewed Python base by immutable digest.
# No download or build is performed by BlackChpok IDE itself.
ARG BASE_IMAGE
FROM ${BASE_IMAGE}
COPY --chown=0:0 syntax_harness.py /opt/blackchpok/syntax_harness.py
ENV PYTHONDONTWRITEBYTECODE=1 PYTHONUNBUFFERED=1
USER 65534:65534
ENTRYPOINT ["/usr/local/bin/python3", "-I", "/opt/blackchpok/syntax_harness.py"]
