use std::{
    any::{TypeId, type_name},
    collections::HashMap,
    sync::atomic::{AtomicUsize, Ordering},
    thread,
};

use crate::EngineError;

use super::{
    Entity,
    entity::{EntityLocation, EntitySlot},
    storage::{Archetype, Column, Component, ComponentBundle, Event, validate_and_sort},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchetypeInfo {
    pub entity_count: usize,
    pub component_names: Vec<&'static str>,
}

#[derive(Default)]
pub struct World {
    slots: Vec<EntitySlot>,
    archetypes: Vec<Archetype>,
    events: HashMap<TypeId, Box<dyn EventQueueDyn>>,
    alive_entities: usize,
    tick: u64,
}

impl World {
    pub fn spawn<B: ComponentBundle>(&mut self, bundle: B) -> Result<Entity, EngineError> {
        let mut entries = bundle.into_entries();
        validate_and_sort(&mut entries)?;
        let archetype = self.archetype_for(&entries);
        let entity = self.allocate_entity();
        let tick = self.bump_tick();
        let row = self.archetypes[archetype].push(entity, entries, tick)?;
        self.slots[entity.index() as usize].location = Some(EntityLocation { archetype, row });
        self.alive_entities += 1;
        Ok(entity)
    }

    pub fn despawn(&mut self, entity: Entity) -> Result<(), EngineError> {
        let location = self.location(entity)?;
        self.bump_tick();
        self.archetypes[location.archetype].swap_remove(location.row);
        if location.row < self.archetypes[location.archetype].entities.len() {
            let moved = self.archetypes[location.archetype].entities[location.row];
            self.slots[moved.index() as usize].location = Some(EntityLocation {
                archetype: location.archetype,
                row: location.row,
            });
        }
        let slot = &mut self.slots[entity.index() as usize];
        slot.generation = slot.generation.wrapping_add(1);
        slot.location = None;
        self.alive_entities -= 1;
        Ok(())
    }

    pub fn get<T: Component>(&self, entity: Entity) -> Result<&T, EngineError> {
        let location = self.location(entity)?;
        self.archetypes[location.archetype]
            .column::<T>()
            .map(|column| column.value(location.row))
            .ok_or_else(|| missing_component::<T>(entity))
    }

    pub fn get_mut<T: Component>(&mut self, entity: Entity) -> Result<&mut T, EngineError> {
        let location = self.location(entity)?;
        let tick = self.bump_tick();
        let column = self.archetypes[location.archetype]
            .column_mut::<T>()
            .ok_or_else(|| missing_component::<T>(entity))?;
        column.set_changed_tick(location.row, tick);
        Ok(column.value_mut(location.row))
    }

    pub fn for_each<T: Component>(&self, mut f: impl FnMut(Entity, &T)) -> usize {
        let mut count = 0;
        for archetype in &self.archetypes {
            if let Some(column) = archetype.column::<T>() {
                for (row, entity) in archetype.entities.iter().copied().enumerate() {
                    f(entity, column.value(row));
                    count += 1;
                }
            }
        }
        count
    }

    pub fn for_each_mut<T: Component>(&mut self, mut f: impl FnMut(Entity, &mut T)) -> usize {
        let tick = self.bump_tick();
        let mut count = 0;
        for archetype in &mut self.archetypes {
            let entities = archetype.entities.clone();
            if let Some(column) = archetype.column_mut::<T>() {
                for (row, entity) in entities.into_iter().enumerate() {
                    column.set_changed_tick(row, tick);
                    f(entity, column.value_mut(row));
                    count += 1;
                }
            }
        }
        count
    }

    pub fn for_each2<A: Component, B: Component>(
        &self,
        mut f: impl FnMut(Entity, &A, &B),
    ) -> Result<usize, EngineError> {
        reject_duplicate_query::<A, B>()?;
        let mut count = 0;
        for archetype in &self.archetypes {
            if let (Some(a), Some(b)) = (archetype.column::<A>(), archetype.column::<B>()) {
                for (row, entity) in archetype.entities.iter().copied().enumerate() {
                    f(entity, a.value(row), b.value(row));
                    count += 1;
                }
            }
        }
        Ok(count)
    }

    pub fn for_each2_mut<A: Component, B: Component>(
        &mut self,
        mut f: impl FnMut(Entity, &mut A, &B),
    ) -> Result<usize, EngineError> {
        reject_duplicate_query::<A, B>()?;
        let tick = self.bump_tick();
        let mut count = 0;
        for archetype in &mut self.archetypes {
            let entities = archetype.entities.clone();
            if let Some((a, b)) = archetype.two_columns_mut::<A, B>() {
                count += run_query2_mut(&entities, a, b, tick, &mut f);
            }
        }
        Ok(count)
    }

    pub fn for_each2_mut_parallel<A, B, F>(&mut self, f: F) -> Result<usize, EngineError>
    where
        A: Component,
        B: Component,
        F: Fn(Entity, &mut A, &B) + Sync,
    {
        reject_duplicate_query::<A, B>()?;
        let tick = self.bump_tick();
        let total = AtomicUsize::new(0);
        let f = &f;
        thread::scope(|scope| {
            for archetype in &mut self.archetypes {
                let total = &total;
                scope.spawn(move || {
                    let entities = archetype.entities.clone();
                    if let Some((a, b)) = archetype.two_columns_mut::<A, B>() {
                        total.fetch_add(
                            run_query2_mut(&entities, a, b, tick, &mut |entity, a, b| {
                                f(entity, a, b);
                            }),
                            Ordering::Relaxed,
                        );
                    }
                });
            }
        });
        Ok(total.load(Ordering::Relaxed))
    }

    pub fn component_changed_since<T: Component>(
        &self,
        entity: Entity,
        since_tick: u64,
    ) -> Result<bool, EngineError> {
        let location = self.location(entity)?;
        let column = self.archetypes[location.archetype]
            .column::<T>()
            .ok_or_else(|| missing_component::<T>(entity))?;
        Ok(column.changed_tick(location.row) > since_tick)
    }

    pub fn send_event<T: Event>(&mut self, event: T) {
        self.bump_tick();
        let queue = self
            .events
            .entry(TypeId::of::<T>())
            .or_insert_with(|| Box::new(EventQueue::<T>::default()));
        queue
            .as_any_mut()
            .downcast_mut::<EventQueue<T>>()
            .expect("event queue type must match TypeId")
            .events
            .push(event);
    }

    pub fn drain_events<T: Event>(&mut self) -> Vec<T> {
        self.events
            .get_mut(&TypeId::of::<T>())
            .and_then(|queue| queue.as_any_mut().downcast_mut::<EventQueue<T>>())
            .map(|queue| std::mem::take(&mut queue.events))
            .unwrap_or_default()
    }

    pub fn pending_event_count<T: Event>(&self) -> usize {
        self.events
            .get(&TypeId::of::<T>())
            .and_then(|queue| queue.as_any().downcast_ref::<EventQueue<T>>())
            .map(|queue| queue.events.len())
            .unwrap_or(0)
    }

    pub fn current_tick(&self) -> u64 {
        self.tick
    }

    pub fn len(&self) -> usize {
        self.alive_entities
    }

    pub fn is_empty(&self) -> bool {
        self.alive_entities == 0
    }

    pub fn archetype_count(&self) -> usize {
        self.archetypes.len()
    }

    pub fn archetype_infos(&self) -> Vec<ArchetypeInfo> {
        self.archetypes
            .iter()
            .map(|archetype| ArchetypeInfo {
                entity_count: archetype.entities.len(),
                component_names: archetype.component_names().to_vec(),
            })
            .collect()
    }

    fn allocate_entity(&mut self) -> Entity {
        let index = self.slots.len() as u32;
        self.slots.push(EntitySlot {
            generation: 0,
            location: None,
        });
        Entity::new(index, 0)
    }

    fn archetype_for(&mut self, entries: &[super::storage::ComponentEntry]) -> usize {
        if let Some(index) = self
            .archetypes
            .iter()
            .position(|archetype| archetype.matches(entries))
        {
            return index;
        }
        self.archetypes.push(Archetype::new(entries));
        self.archetypes.len() - 1
    }

    fn location(&self, entity: Entity) -> Result<EntityLocation, EngineError> {
        let Some(slot) = self.slots.get(entity.index() as usize) else {
            return Err(entity_not_alive(entity));
        };
        if slot.generation != entity.generation() {
            return Err(entity_not_alive(entity));
        }
        slot.location.ok_or_else(|| entity_not_alive(entity))
    }

    fn bump_tick(&mut self) -> u64 {
        self.tick = self.tick.saturating_add(1);
        self.tick
    }
}

fn run_query2_mut<A: Component, B: Component>(
    entities: &[Entity],
    a: &mut Column<A>,
    b: &Column<B>,
    tick: u64,
    f: &mut impl FnMut(Entity, &mut A, &B),
) -> usize {
    for (row, entity) in entities.iter().copied().enumerate() {
        a.set_changed_tick(row, tick);
        f(entity, a.value_mut(row), b.value(row));
    }
    entities.len()
}

fn reject_duplicate_query<A: Component, B: Component>() -> Result<(), EngineError> {
    if TypeId::of::<A>() == TypeId::of::<B>() {
        return Err(EngineError::EcsQueryDuplicateComponent {
            component: type_name::<A>(),
        });
    }
    Ok(())
}

fn missing_component<T: Component>(entity: Entity) -> EngineError {
    EngineError::EcsMissingComponent {
        entity: entity.to_string(),
        component: type_name::<T>(),
    }
}

fn entity_not_alive(entity: Entity) -> EngineError {
    EngineError::EcsEntityNotAlive {
        index: entity.index(),
        generation: entity.generation(),
    }
}

trait EventQueueDyn: Send + Sync {
    fn as_any(&self) -> &dyn std::any::Any;
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any;
}

struct EventQueue<T: Event> {
    events: Vec<T>,
}

impl<T: Event> Default for EventQueue<T> {
    fn default() -> Self {
        Self { events: Vec::new() }
    }
}

impl<T: Event> EventQueueDyn for EventQueue<T> {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}
