// SPDX-License-Identifier: MIT

// The installers (packaging/) say Orbe opens projects and scenes. scripts/check-file-associations.py
// checks they agree with each other; this checks the engine reads what they register: the loaders
// recognise each scene extension, a scene saved under each of them loads back whatever the case of
// its extension, and a damaged file is refused with an error instead of a crash.

#include "tests/test_macros.h"

TEST_FORCE_LINK(test_file_associations)

#include "core/io/file_access.h"
#include "core/io/resource_loader.h"
#include "core/io/resource_saver.h"
#include "scene/main/node.h"
#include "scene/resources/packed_scene.h"
#include "tests/test_utils.h"

namespace TestFileAssociations {

// The scene extensions the macOS bundle, the desktop entry and the Windows package register that the
// resource loaders handle themselves (.escn is a Blender export, read through the editor's importer).
static const char *SCENE_EXTENSIONS[] = { "tscn", "scn" };

TEST_CASE("[SceneTree][FileAssociations] The loaders recognise every scene extension the installers register") {
	List<String> extensions;
	ResourceLoader::get_recognized_extensions_for_type("PackedScene", &extensions);
	for (const char *extension : SCENE_EXTENSIONS) {
		CHECK_MESSAGE(extensions.find(String(extension)) != nullptr, vformat("A PackedScene should load from .%s files.", extension));
	}

	List<String> any;
	ResourceLoader::get_recognized_extensions_for_type("", &any);
	CHECK_MESSAGE(any.find(String("tres")) != nullptr, "A resource should load from .tres files.");
	CHECK_MESSAGE(any.find(String("res")) != nullptr, "A resource should load from .res files.");
}

TEST_CASE("[SceneTree][FileAssociations] A scene saved under each extension opens again, in any case") {
	for (const char *extension : SCENE_EXTENSIONS) {
		for (const String &shown : { String(extension), String(extension).to_upper() }) {
			Node *root = memnew(Node);
			root->set_name("Associated");
			Node *child = memnew(Node);
			child->set_name("Child");
			root->add_child(child);
			child->set_owner(root);

			Ref<PackedScene> scene = memnew(PackedScene);
			REQUIRE(scene->pack(root) == OK);
			memdelete(root);

			const String path = TestUtils::get_temp_path("file_associations." + shown);
			REQUIRE_MESSAGE(ResourceSaver::save(scene, path) == OK, vformat("The scene should save as .%s.", shown));

			Error err = OK;
			Ref<PackedScene> loaded = ResourceLoader::load(path, "PackedScene", ResourceFormatLoader::CACHE_MODE_IGNORE, &err);
			REQUIRE_MESSAGE(err == OK, vformat("The scene should load from .%s.", shown));
			REQUIRE(loaded.is_valid());

			Node *instance = loaded->instantiate();
			REQUIRE(instance != nullptr);
			CHECK(instance->get_name() == "Associated");
			CHECK(instance->get_child_count() == 1);
			memdelete(instance);
		}
	}
}

TEST_CASE("[SceneTree][FileAssociations] A damaged file of each scene extension is refused without a crash") {
	for (const char *extension : SCENE_EXTENSIONS) {
		const String path = TestUtils::get_temp_path(String("file_associations_damaged.") + extension);
		{
			Ref<FileAccess> file = FileAccess::open(path, FileAccess::WRITE);
			REQUIRE(file.is_valid());
			file->store_string("this is not a scene, and not a resource either\n");
		}

		Error err = OK;
		ERR_PRINT_OFF;
		Ref<Resource> loaded = ResourceLoader::load(path, "PackedScene", ResourceFormatLoader::CACHE_MODE_IGNORE, &err);
		ERR_PRINT_ON;
		CHECK_MESSAGE(loaded.is_null(), vformat("A damaged .%s should not load.", extension));
		CHECK_MESSAGE(err != OK, vformat("A damaged .%s should report an error.", extension));
	}
}

} // namespace TestFileAssociations
