# Operator supplies a reviewed, locally available Python base by immutable digest.
ARG BASE_IMAGE
FROM ${BASE_IMAGE}
COPY --chown=0:0 guardian_harness.py /opt/blackchpok/guardian_harness.py
RUN chmod 0555 /opt/blackchpok/guardian_harness.py
USER 65534:65534
ENTRYPOINT ["/opt/blackchpok/guardian_harness.py"]
