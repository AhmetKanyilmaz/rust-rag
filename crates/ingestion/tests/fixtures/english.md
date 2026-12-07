# Architecture Notes

The ingestion pipeline keeps paragraphs and headings available to retrieval.
It preserves Unicode text, source filenames, and byte offsets.

## Local Processing

Documents are parsed without calling a remote service.
