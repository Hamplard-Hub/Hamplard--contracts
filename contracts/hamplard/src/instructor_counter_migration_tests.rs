use super::*;

#[test]
fn persistent_instructor_counters_take_precedence_over_both_legacy_generations() {
    let env = Env::default();
    let contract_id = Address::generate(&env);
    let instructor = Address::generate(&env);

    env.as_contract(&contract_id, || {
        env.storage().persistent().set(
            &DataKey2::InstructorCourseCountPersistent(instructor.clone()), &9u32,
        );
        env.storage().persistent().set(
            &DataKey2::InstructorPendingCountPersistent(instructor.clone()), &8u32,
        );
        env.storage().instance().set(
            &DataKey2::InstructorCourseCountLegacy(instructor.clone()), &7u32,
        );
        env.storage().instance().set(
            &DataKey2::InstructorPendingCountLegacy(instructor.clone()), &6u32,
        );
        env.storage().instance().set(
            &DataKey::InstructorCourseCount(instructor.clone()), &5u32,
        );
        env.storage().instance().set(
            &DataKey::InstructorPendingCourseCount(instructor.clone()), &4u32,
        );

        assert_eq!(HamplardContract::read_instructor_course_count(&env, &instructor), 9);
        assert_eq!(HamplardContract::read_instructor_pending_course_count(&env, &instructor), 8);
    });
}

#[test]
fn readers_fall_back_through_both_legacy_generations_in_order() {
    let env = Env::default();
    let contract_id = Address::generate(&env);
    let instructor = Address::generate(&env);

    env.as_contract(&contract_id, || {
        env.storage().instance().set(
            &DataKey2::InstructorCourseCountLegacy(instructor.clone()), &7u32,
        );
        env.storage().instance().set(
            &DataKey2::InstructorPendingCountLegacy(instructor.clone()), &6u32,
        );
        env.storage().instance().set(
            &DataKey::InstructorCourseCount(instructor.clone()), &5u32,
        );
        env.storage().instance().set(
            &DataKey::InstructorPendingCourseCount(instructor.clone()), &4u32,
        );

        assert_eq!(HamplardContract::read_instructor_course_count(&env, &instructor), 7);
        assert_eq!(HamplardContract::read_instructor_pending_course_count(&env, &instructor), 6);

        env.storage().instance().remove(
            &DataKey2::InstructorCourseCountLegacy(instructor.clone()),
        );
        env.storage().instance().remove(
            &DataKey2::InstructorPendingCountLegacy(instructor.clone()),
        );

        assert_eq!(HamplardContract::read_instructor_course_count(&env, &instructor), 5);
        assert_eq!(HamplardContract::read_instructor_pending_course_count(&env, &instructor), 4);

        env.storage().instance().remove(&DataKey::InstructorCourseCount(instructor.clone()));
        env.storage().instance().remove(
            &DataKey::InstructorPendingCourseCount(instructor.clone()),
        );

        assert_eq!(HamplardContract::read_instructor_course_count(&env, &instructor), 0);
        assert_eq!(HamplardContract::read_instructor_pending_course_count(&env, &instructor), 0);
    });
}
