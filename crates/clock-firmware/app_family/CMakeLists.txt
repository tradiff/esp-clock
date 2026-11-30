idf_component_register(REQUIRES esp_app_format)

# esp-idf-sys uses a fixed CMake project name; retain its version and override
# only the application descriptor's family name.
set(app_format_dir "$ENV{IDF_PATH}/components/esp_app_format")
get_source_file_property(definitions "${app_format_dir}/esp_app_desc.c" DIRECTORY "${app_format_dir}" COMPILE_DEFINITIONS)
if(NOT definitions)
    message(FATAL_ERROR "esp_app_desc.c compile definitions unavailable")
endif()
list(FILTER definitions EXCLUDE REGEX "^ *PROJECT_NAME=")
list(APPEND definitions "PROJECT_NAME=\"esp-clock\"")
set_source_files_properties("${app_format_dir}/esp_app_desc.c" DIRECTORY "${app_format_dir}"
    PROPERTIES COMPILE_DEFINITIONS "${definitions}")
