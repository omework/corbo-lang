#include "../../stdlib/native/compiler-support.hpp"
#include <cassert>
#include <new>
#include <string>
static bool fail_allocation = false;
void *operator new(std::size_t n) {
  if (fail_allocation)
    throw std::bad_alloc();
  if (auto *p = std::malloc(n ? n : 1))
    return p;
  throw std::bad_alloc();
}
void operator delete(void *p) noexcept { std::free(p); }
void operator delete(void *p, std::size_t) noexcept { std::free(p); }
static_assert(noexcept(corbo_stack_open(1)),
              "runtime C ABI must not propagate exceptions");
int main(int argc, char **argv) {
  if (argc > 1 && std::string(argv[1]) == "allocation") {
    fail_allocation = true;
    corbo_stack_open(4096);
    return 3;
  }
  using namespace corbo_generated;
  auto *s = corbo_stack_open(1024 * 1024);
  static const unsigned char literal[]={1,0,3,4};
  auto immutable=corbo_address_static(literal,4,1);
  const auto initial=corbo_stack_info(s);
  auto middle=corbo_address_derive(s,immutable,1,2,1);
  assert(corbo_address_read(s,middle,0,2,1)==literal+1);
  auto static_word=corbo_address_export(s,middle);
  auto imported_static=corbo_address_import(s,static_word,2,1);
  assert(corbo_address_pointer(s,imported_static,0,2,1)==literal+1);
  assert(corbo_stack_info(s).committed_bytes==initial.committed_bytes);
  assert(corbo_stack_info(s).live_slots==initial.live_slots);
  if(argc>1 && std::string(argv[1])=="static-write")corbo_address_access(s,middle,0,1,1);
  if(argc>1 && std::string(argv[1])=="static-bounds")corbo_address_read(s,middle,0,3,1);
  auto page = corbo_stack_info(s).page_size;
  // No registration, heap allocation or commitment for nested marks, LIFO
  // reservations or the same number of derived views as the decoder scratch.
  fail_allocation = true;
  auto outer_mark = corbo_stack_mark(s);
  auto scratch = corbo_stack_reserve(s, 131072, 8, 0);
  auto inner = corbo_stack_mark(s);
  for (uint64_t i = 0; i < 131072; ++i) {
    auto byte = corbo_address_derive(s, scratch, i, 1, 1);
    assert(byte.start == scratch.start + i && byte.end == byte.start + 1);
    auto temp = corbo_stack_reserve(s, 8, 8, 0);
    corbo_stack_release(s, temp);
  }
  corbo_stack_reset(s, inner);
  corbo_stack_release(s, scratch);
  corbo_stack_reset(s, outer_mark);
  fail_allocation = false;
  assert(corbo_stack_info(s).cursor == initial.cursor);
  assert(corbo_stack_info(s).committed_bytes == initial.committed_bytes);
  Ref root;
  reserve(s, root, page * 3, 8, page);
  auto *reserved = corbo_address_pointer(s, root.address, 0, page * 3, 8);
  assert(reserved == root.data);
  auto owner = view(s, root, page * 2, 8, 8);
  auto child = view(s, owner, 4, 4, 4);
  assert(owner.data == root.data + page * 2);
  assert(child.data == owner.data + 4);
  // Selection is by exact storage, not numerical pointer or payload equality.
  auto prefix = view(s, owner, 0, 4, 4);
  assert(owner.data == prefix.data && !same_binding(owner, prefix));
  assert(same_binding(owner, view(s, owner, 0, 8, 8)));
  assert(!same_binding(constant(11), constant(11)));
  assert(argument_payload(owner) == owner.data);
  assert(corbo_stack_info(s).committed_bytes == 0);
  // Non-null roots exist before backing; derived access commits only its span.
  store(s, owner, K{64, 0}, 5);
  assert(corbo_stack_info(s).committed_bytes == page);
  assert(corbo_address_pointer(s, root.address, 0, page * 3, 8) == reserved);
  assert(corbo_stack_info(s).committed_bytes == page);
  if (argc > 1 && std::string(argv[1]) == "bounds") {
    load(s, child, K{64, 0});
    return 3;
  }
  if (argc > 1 && std::string(argv[1]) == "tail") {
    corbo_address_pointer(s, root.address, page * 3, 1, 1);
    return 3;
  }
  store(s, child, K{32, 0}, 9);
  assert(load(s, owner, K{64, 0}) == ((uint64_t(9) << 32) | 5));
  const auto backed = corbo_stack_info(s).committed_bytes;
  auto word = corbo_address_export(s, owner.address);
  auto imported = corbo_address_import(s, word, 8, 8);
  assert(corbo_address_pointer(s, imported, 0, 8, 8) == owner.data);
  assert(corbo_stack_info(s).committed_bytes == backed);
  if (argc > 1 && std::string(argv[1]) == "link-bounds") {
    corbo_address_import(s, word, 16, 8);
    return 3;
  }
  Ref record;
  reserve(s, record, 8, 8, 0);
  Cell cell{1, 0, 8, 8};
  // Ordinary inline positions require no native entry or payload access.
  auto inline_value = view(s, record, 0, 8, 8);
  fail_allocation = true;
  clear_cell(s, record, cell);
  bind_cell(s, record, cell, inline_value);
  fail_allocation = false;
  store(s, component(s, record, cell), K{64, 0}, 11);
  assert(component(s, record, cell).data == record.data);
  bind_cell(s, record, cell, owner);
  assert(component(s, record, cell).data == owner.data);
  store(s, component(s, record, cell), K{64, 0}, 13);
  assert(load(s, owner, K{64, 0}) == 13);
  Cell outer{2, 0, 8, 8};
  assert(component(s, record, outer).data == record.data);
  assert(load(s, component(s, record, outer), K{64, 0}) == 11);
  clear_cell(s, record, cell);
  assert(load(s, component(s, record, cell), K{64, 0}) == 11);
  bind_cell(s, record, cell, owner);
  assert(component(s, record, cell).data == owner.data);
  assert(component(s, record, outer).data == record.data);
  clear_cell(s, record, cell);
  assert(component(s, record, cell).data == record.data);
  Ref sequence_storage,sequence_descriptor,slice;
  reserve(s,sequence_storage,page*2,page,page);
  reserve(s,sequence_descriptor,16,8,0);reserve(s,slice,16,8,0);
  initialize_bytes(s,sequence_descriptor,sequence_storage);
  auto position=corbo_position_binding(s,sequence_descriptor.address,0);
  assert(corbo_address_info(s,position.current.address).size==0);
  assert(corbo_address_info(s,position.growth_limit.address).size==page*2);
  auto committed_before=corbo_stack_info(s).committed_bytes;
  auto prepared=corbo_position_prepare(s,sequence_descriptor.address,0,8,1);
  assert(corbo_stack_info(s).committed_bytes==committed_before);
  if(argc>1 && std::string(argv[1])=="position-count")
    commit_backing(s,sequence_descriptor,prepared,9,1);
  std::memset(corbo_address_access(prepared.stack,prepared.address,0,8,1),42,8);
  commit_backing(s,sequence_descriptor,prepared,8,1);
  assert(load(s,view(s,sequence_descriptor,8,8,8),K{64,0})==8);
  assert(corbo_address_info(s,corbo_position_binding(s,sequence_descriptor.address,0).current.address).size==8);
  auto payload_view=backing(s,sequence_descriptor,8,1);
  assert(payload_view.data==sequence_storage.data);
  byte_range(s,slice,sequence_descriptor,2,6);
  auto derived=corbo_position_binding(s,slice.address,0);
  assert(!derived.growth_limit.stack && corbo_address_info(s,derived.current.address).size==4);
  if(argc>1 && std::string(argv[1])=="position-derived")
    corbo_position_prepare(s,slice.address,0,1,1);
  release(s,slice);release(s,sequence_descriptor);release(s,sequence_storage);
  release(s, record);
  auto stale = root.address;
  release(s, root);
  if (argc > 1 && std::string(argv[1]) == "link-stale") {
    corbo_address_import(s, word, 8, 8);
    return 3;
  }
  if (argc > 1 && std::string(argv[1]) == "stale") {
    corbo_address_pointer(s, stale, 0, 8, 8);
    return 3;
  }
  corbo_stack_reclaim(s);
  corbo_stack_close(s);
}
