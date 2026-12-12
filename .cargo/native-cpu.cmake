# The binding builds llama.cpp's internal common library. Disable its optional
# HTTPS and subprocess components for the in-process distribution.
if(CMAKE_SOURCE_DIR MATCHES "/llama\\.cpp$")
    set(LLAMA_OPENSSL OFF CACHE BOOL "Disable llama.cpp HTTPS support")
    set(LLAMA_SUBPROCESS OFF CACHE BOOL "Disable llama.cpp subprocess support")
endif()
